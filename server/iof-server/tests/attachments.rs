//! What plugins attach to flags and flag templates (IOF-403): declared in `describe`, kept
//! as given once the schema and the plugin's check take it, copied from a template to each
//! flag made from it, and carried by decision hook questions and webhook events. See
//! `design/plugins.md`, "Attachments". The probe's `note` refuses the text `refuse`.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::{Attached, Install, TIMEOUT, text_plugin_declaring};

/// The probe's grant: the default project, as an operator.
fn granted() -> Value {
    json!({"projects": ["default"], "role": "operator", "storage_bytes": 65536})
}

/// A server with the probe installed as `probe`, granted the default project and on, and
/// the flag `radio`.
async fn probed() -> Install {
    let install = Install::new().await;
    install.probe("probe", granted(), json!({})).await;
    install.flag("radio").await;
    install
}

const NOTE: &str = "/v1/flags/radio/attachments/probe/note";

async fn flag(install: &Install, name: &str) -> Value {
    install
        .ok(Method::GET, &format!("/v1/flags/{name}"), None)
        .await
}

async fn key(install: &Install, name: &str, access: Value) -> String {
    let mut body = json!({"name": name, "kind": "operator"});
    body.as_object_mut()
        .unwrap()
        .extend(access.as_object().unwrap().clone());
    let made = install.ok(Method::POST, "/v1/keys", Some(body)).await;
    made["key"].as_str().unwrap().to_owned()
}

fn text_plugin(attachments: &[Attached]) -> Vec<u8> {
    text_plugin_declaring("text", &[], attachments)
}

fn note_schema() -> Value {
    json!({"type": "object", "properties": {"text": {"type": "string", "title": "Text"}}})
}

#[tokio::test]
async fn a_plugin_declares_its_attachments_and_the_project_it_is_granted_lists_them() {
    let install = Install::new().await;
    let attached = [Attached {
        name: "rollout",
        title: "Rollout",
        schema: note_schema(),
    }];
    install
        .install("text", &text_plugin(&attached), 1 << 20, TIMEOUT)
        .await;

    let shown = install.show("text").await;
    assert_eq!(
        shown["attachments"],
        json!([{"name": "rollout", "title": "Rollout", "schema": note_schema()}])
    );
    // Not granted the project, so not offered there.
    let listed = install
        .ok(Method::GET, "/v1/plugin-attachments", None)
        .await;
    assert_eq!(listed, json!({"attachments": []}));

    install.grant("text", granted()).await;
    let listed = install
        .ok(Method::GET, "/v1/plugin-attachments", None)
        .await;
    let off = json!({"plugin": "text", "name": "rollout", "title": "Rollout",
                     "schema": note_schema(), "plugin_on": false});
    assert_eq!(listed, json!({"attachments": [off]}));
    install.enable("text", true).await;
    let listed = install
        .ok(Method::GET, "/v1/plugin-attachments", None)
        .await;
    assert_eq!(listed["attachments"][0]["plugin_on"], true);
}

#[tokio::test]
async fn a_plugin_whose_attachments_iof_cannot_read_is_not_installed() {
    let install = Install::new().await;
    let cases = [
        (
            vec![Attached {
                name: "a__b",
                title: "A",
                schema: note_schema(),
            }],
            "cannot name an attachment",
        ),
        (
            vec![
                Attached {
                    name: "a",
                    title: "A",
                    schema: note_schema(),
                },
                Attached {
                    name: "a",
                    title: "Again",
                    schema: note_schema(),
                },
            ],
            "not a name of its own",
        ),
        (
            vec![Attached {
                name: "a",
                title: "A",
                schema: json!({"type": "string"}),
            }],
            "a schema that is not one IoF reads",
        ),
        (
            vec![Attached {
                name: "a",
                title: "A",
                schema: json!({"type": "object", "properties": {"x": {"type": "string",
                                                               "pattern": "^a"}}}),
            }],
            "a schema that is not one IoF reads",
        ),
        (
            vec![Attached {
                name: "a",
                title: "A",
                schema: json!({"type": "object", "properties": {"help": {"type": "string"}}}),
            }],
            "iof keeps for its own option --help",
        ),
        (
            vec![Attached {
                name: "a",
                title: " ",
                schema: note_schema(),
            }],
            "no title",
        ),
        (
            vec![Attached {
                name: "a",
                title: "A",
                schema: json!({"type": "object", "properties": {"x": {"type": "string",
                    "iof-choices": {"action": "list", "list": "xs", "value": "id",
                                    "label": "name"}}}}),
            }],
            "which it does not describe",
        ),
    ];
    for (attached, said) in cases {
        let body = json!({
            "name": "text",
            "component": base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                text_plugin(&attached),
            ),
        });
        let refused = install
            .refused(
                StatusCode::BAD_REQUEST,
                Method::POST,
                "/v1/plugins",
                Some(body),
            )
            .await;
        assert!(refused.contains(said), "{said}: {refused}");
        assert!(refused.contains("attachment"), "{refused}");
    }
}

#[tokio::test]
async fn a_value_is_set_on_a_flag_and_shown_with_it() {
    let install = probed().await;
    install
        .ok(Method::PUT, NOTE, Some(json!({"text": "hello"})))
        .await;

    let shown = flag(&install, "radio").await;
    assert_eq!(
        shown["attachments"],
        json!([{"plugin": "probe", "name": "note", "value": {"text": "hello"},
                "title": "Probe note", "plugin_on": true}])
    );
    let listed = install.ok(Method::GET, "/v1/flags", None).await;
    assert_eq!(
        listed["flags"][0]["attachments"],
        json!([{"plugin": "probe", "name": "note", "value": {"text": "hello"}}])
    );

    // A second set replaces it; a removal takes it away.
    install
        .ok(Method::PUT, NOTE, Some(json!({"text": "again"})))
        .await;
    assert_eq!(
        flag(&install, "radio").await["attachments"][0]["value"],
        json!({"text": "again"})
    );
    install.ok(Method::DELETE, NOTE, None).await;
    assert_eq!(flag(&install, "radio").await["attachments"], Value::Null);
    install
        .refused(StatusCode::NOT_FOUND, Method::DELETE, NOTE, None)
        .await;

    let log = install.log("/v1/change-log").await;
    let logged: Vec<(&str, &Value)> = log
        .iter()
        .filter(|(.., action, _)| action.ends_with("_flag_attachment"))
        .map(|(.., action, detail)| (action.as_str(), detail))
        .collect();
    assert_eq!(logged.len(), 3, "{logged:?}");
    assert!(logged.contains(&(
        "remove_flag_attachment",
        &json!({"flag": "radio", "plugin": "probe", "attachment": "note", "value": null})
    )));
    assert!(logged.contains(&(
        "set_flag_attachment",
        &json!({"flag": "radio", "plugin": "probe", "attachment": "note",
                "value": {"text": "hello"}})
    )));
}

#[tokio::test]
async fn a_value_its_schema_or_its_plugin_refuses_is_not_stored() {
    let install = probed().await;
    let refused = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            NOTE,
            Some(json!({"text": 5})),
        )
        .await;
    assert!(refused.contains("\"text\""), "{refused}");
    let refused = install
        .refused(StatusCode::BAD_REQUEST, Method::PUT, NOTE, Some(json!({})))
        .await;
    assert!(refused.contains("text"), "{refused}");

    let refused = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            NOTE,
            Some(json!({"text": "refuse"})),
        )
        .await;
    assert!(
        refused.contains("the plugin \"probe\" refuses the attachment \"note\": the probe refuses the note of radio"),
        "{refused}"
    );

    // A check may only read.
    let refused = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            NOTE,
            Some(json!({"text": "write"})),
        )
        .await;
    assert!(refused.contains("tried to change something"), "{refused}");

    for (path, said) in [
        (
            "/v1/flags/radio/attachments/probe/other",
            "no plugin \"probe\" granted this project has the attachment \"other\"",
        ),
        (
            "/v1/flags/radio/attachments/nothing/note",
            "no plugin \"nothing\"",
        ),
        ("/v1/flags/nothing/attachments/probe/note", "no flag"),
    ] {
        let refused = install
            .refused(
                StatusCode::NOT_FOUND,
                Method::PUT,
                path,
                Some(json!({"text": "x"})),
            )
            .await;
        assert!(refused.contains(said), "{refused}");
    }
    // Not granted the project.
    let (status, _) = install
        .call(
            &install.root,
            "lab",
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "radio"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, answer) = install
        .call(
            &install.root,
            "lab",
            Method::PUT,
            NOTE,
            Some(json!({"text": "x"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{answer}");

    assert_eq!(flag(&install, "radio").await["attachments"], Value::Null);

    // A check that fails stops the plugin, and stores nothing.
    let refused = install
        .refused(
            StatusCode::CONFLICT,
            Method::PUT,
            NOTE,
            Some(json!({"text": "panic"})),
        )
        .await;
    assert!(refused.contains("the plugin has failed"), "{refused}");
    assert_eq!(install.show("probe").await["state"], "failed");
    assert_eq!(flag(&install, "radio").await["attachments"], Value::Null);
}

#[tokio::test]
async fn whoever_may_set_a_flags_field_values_sets_its_attachments() {
    let install = probed().await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "lab"})))
        .await;
    let viewer = key(&install, "viewer", json!({"role": "viewer"})).await;
    let grouped = key(
        &install,
        "grouped",
        json!({"role": "admin", "groups": ["lab"]}),
    )
    .await;
    let own = key(&install, "own", json!({"role": "admin", "own_flags": true})).await;
    let operator = key(&install, "operator", json!({"role": "operator"})).await;

    let body = Some(json!({"text": "x"}));
    for (token, method) in [
        (&viewer, Method::PUT),
        (&grouped, Method::PUT),
        (&own, Method::PUT),
        (&viewer, Method::DELETE),
        (&grouped, Method::DELETE),
        (&own, Method::DELETE),
    ] {
        let (status, answer) = install
            .call(token, "default", method, NOTE, body.clone())
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    }
    let (status, answer) = install
        .call(&operator, "default", Method::PUT, NOTE, body.clone())
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");

    // A flag the key made is its own.
    let (status, _) = install
        .call(
            &own,
            "default",
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "mine"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, answer) = install
        .call(
            &own,
            "default",
            Method::PUT,
            "/v1/flags/mine/attachments/probe/note",
            body,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
    let readers = install
        .call(
            &viewer,
            "default",
            Method::GET,
            "/v1/plugin-attachments",
            None,
        )
        .await;
    assert_eq!(readers.0, StatusCode::OK);
    assert_eq!(readers.1["attachments"][0]["name"], "note");
}

async fn template(install: &Install, body: Value) -> (StatusCode, Value) {
    install
        .send(Method::POST, "/v1/flag-templates", Some(body))
        .await
}

fn note(text: &str) -> Value {
    json!([{"plugin": "probe", "name": "note", "value": {"text": text}}])
}

#[tokio::test]
async fn a_template_carries_attachments_and_a_flag_made_from_it_gets_a_copy() {
    let install = probed().await;
    let (status, made) = template(
        &install,
        json!({"name": "noted", "attachments": note("from the template")}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let shown = json!([{"plugin": "probe", "name": "note", "value": {"text": "from the template"},
                        "title": "Probe note", "plugin_on": true}]);
    assert_eq!(made["attachments"], shown);
    assert_eq!(
        install
            .ok(Method::GET, "/v1/flag-templates/noted", None)
            .await["attachments"],
        shown
    );

    install
        .ok(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "made", "template": "noted"})),
        )
        .await;
    assert_eq!(flag(&install, "made").await["attachments"], shown);

    // A change to the template leaves the flag's copy as it was, and its own set stays its
    // own.
    install
        .ok(
            Method::PUT,
            "/v1/flag-templates/noted",
            Some(json!({"attachments": note("changed")})),
        )
        .await;
    assert_eq!(flag(&install, "made").await["attachments"], shown);

    let refused = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            "/v1/flag-templates/noted",
            Some(json!({"attachments": note("refuse")})),
        )
        .await;
    assert!(
        refused.contains("the probe refuses the note of noted"),
        "{refused}"
    );
    let (status, answer) = template(
        &install,
        json!({"name": "bad", "attachments": note("refuse")}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    let (status, answer) = template(
        &install,
        json!({"name": "twice", "attachments": [note("a")[0], note("b")[0]]}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert!(
        answer["error"].as_str().unwrap().contains("twice"),
        "{answer}"
    );
    install
        .refused(
            StatusCode::NOT_FOUND,
            Method::GET,
            "/v1/flag-templates/bad",
            None,
        )
        .await;

    let log = install.log("/v1/change-log").await;
    let created = log
        .iter()
        .find(|(.., action, detail)| action == "create_flag" && detail["name"] == "made")
        .unwrap();
    assert_eq!(created.3["attachments"], note("from the template"));
}

#[tokio::test]
async fn a_plugin_that_is_off_keeps_its_attachments_and_removing_it_takes_them_away() {
    let install = probed().await;
    install
        .ok(Method::PUT, NOTE, Some(json!({"text": "kept"})))
        .await;
    let (status, _) = template(
        &install,
        json!({"name": "noted", "attachments": note("on the template")}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    install.enable("probe", false).await;
    let shown = flag(&install, "radio").await;
    assert_eq!(shown["attachments"][0]["value"], json!({"text": "kept"}));
    assert_eq!(shown["attachments"][0]["plugin_on"], false);
    // Not checked, so a value it would refuse is taken, though its schema still holds it.
    install
        .ok(Method::PUT, NOTE, Some(json!({"text": "refuse"})))
        .await;
    install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            NOTE,
            Some(json!({"text": 1})),
        )
        .await;
    // A flag is made from the template all the same.
    install
        .ok(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "made", "template": "noted"})),
        )
        .await;
    let made = flag(&install, "made").await;
    assert_eq!(
        made["attachments"][0]["value"],
        json!({"text": "on the template"})
    );
    assert_eq!(made["attachments"][0]["plugin_on"], false);

    install.ok(Method::DELETE, "/v1/plugins/probe", None).await;
    assert_eq!(flag(&install, "radio").await["attachments"], Value::Null);
    assert_eq!(flag(&install, "made").await["attachments"], Value::Null);
    assert_eq!(
        install
            .ok(Method::GET, "/v1/flag-templates/noted", None)
            .await["attachments"],
        json!([])
    );
}

async fn questions(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

#[tokio::test]
async fn a_decision_hook_is_asked_with_the_flags_attachments() {
    let install = probed().await;
    install
        .ok(Method::PUT, NOTE, Some(json!({"text": "asked"})))
        .await;
    let (status, _) = template(
        &install,
        json!({"name": "noted", "settings": {"all_devices": "on"},
               "attachments": note("templated")}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let server = MockServer::start().await;
    Mock::given(matchers::method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"allow": true})))
        .mount(&server)
        .await;
    let hook = json!({"url": server.uri(), "timeout_ms": 30000, "on_no_answer": "deny"});
    install
        .ok(Method::POST, "/v1/decision-hooks", Some(hook))
        .await;

    let (status, answer) = install.set_all("radio", "on").await;
    assert!(status.is_success(), "{answer}");
    install
        .ok(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "made", "template": "noted"})),
        )
        .await;

    let asked = questions(&server).await;
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(asked[0]["data"]["flag"], "radio");
    assert_eq!(asked[0]["data"]["attachments"], note("asked"));
    assert_eq!(asked[1]["data"]["flag"], "made");
    assert_eq!(asked[1]["data"]["attachments"], note("templated"));
}

#[tokio::test]
async fn webhooks_are_told_of_a_set_and_of_a_flag_made_with_attachments() {
    let install = probed().await;
    let events = json!(["flag.created", "flag.attachment_set"]);
    install
        .ok(
            Method::POST,
            "/v1/webhooks",
            Some(json!({"url": "http://127.0.0.1:9/", "events": events})),
        )
        .await;
    let (status, _) = template(
        &install,
        json!({"name": "noted", "attachments": note("templated")}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    install
        .ok(Method::PUT, NOTE, Some(json!({"text": "set"})))
        .await;
    install.ok(Method::DELETE, NOTE, None).await;
    install
        .ok(
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "made", "template": "noted"})),
        )
        .await;

    let bodies: Vec<String> = sqlx::query_scalar("SELECT body FROM webhook_deliveries ORDER BY id")
        .fetch_all(&install.pool)
        .await
        .unwrap();
    let told: Vec<Value> = bodies
        .iter()
        .map(|body| serde_json::from_str(body).unwrap())
        .collect();
    let types: Vec<&str> = told
        .iter()
        .map(|event| event["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        types,
        ["flag.attachment_set", "flag.attachment_set", "flag.created"]
    );
    assert_eq!(told[0]["data"]["flag"], "radio");
    assert_eq!(told[0]["data"]["plugin"], "probe");
    assert_eq!(told[0]["data"]["attachment"], "note");
    assert_eq!(told[0]["data"]["value"], json!({"text": "set"}));
    assert_eq!(told[1]["data"]["value"], Value::Null);
    assert_eq!(told[2]["data"]["attachments"], note("templated"));
}

#[tokio::test]
async fn an_export_and_an_import_carry_a_templates_attachments() {
    let install = probed().await;
    let (status, _) = template(
        &install,
        json!({"name": "noted", "attachments": note("exported")}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let exported = install.ok(Method::GET, "/v1/export", None).await;
    let templates = exported["templates"].as_array().unwrap();
    assert_eq!(templates[0]["attachments"], note("exported"));

    let file = json!({"version": 1, "templates": [
        {"name": "imported", "attachments": note("imported")},
    ], "flags": [{"name": "from-file", "template": "imported"}]});
    install.ok(Method::POST, "/v1/import", Some(file)).await;
    assert_eq!(
        install
            .ok(Method::GET, "/v1/flag-templates/imported", None)
            .await["attachments"][0]["value"],
        json!({"text": "imported"})
    );
    assert_eq!(
        flag(&install, "from-file").await["attachments"][0]["value"],
        json!({"text": "imported"})
    );

    let unknown = json!({"version": 1, "templates": [
        {"name": "other", "attachments": [{"plugin": "gone", "name": "note", "value": {}}]},
    ]});
    let (status, answer) = install
        .send(Method::POST, "/v1/import", Some(unknown))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("plugin \"gone\", which is not installed"),
        "{answer}"
    );
}

#[tokio::test]
async fn one_attachment_of_a_template_is_set_and_taken_off_and_the_rest_stays() {
    let install = probed().await;
    let (status, _) = template(
        &install,
        json!({"name": "noted", "description": "Kept", "attachments": note("first")}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let path = "/v1/flag-templates/noted/attachments/probe/note";
    let changed = install
        .ok(Method::PUT, path, Some(json!({"text": "second"})))
        .await;
    assert_eq!(changed["description"], "Kept");
    assert_eq!(
        changed["attachments"][0]["value"],
        json!({"text": "second"})
    );
    let refused = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            path,
            Some(json!({"text": "refuse"})),
        )
        .await;
    assert!(refused.contains("refuses the note of noted"), "{refused}");

    let operator = key(&install, "operator", json!({"role": "operator"})).await;
    let (status, _) = install
        .call(&operator, "default", Method::DELETE, path, None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let taken = install.ok(Method::DELETE, path, None).await;
    assert_eq!(taken["attachments"], json!([]));
    assert_eq!(taken["description"], "Kept");
    install
        .refused(StatusCode::NOT_FOUND, Method::DELETE, path, None)
        .await;
}

/// A template's attachment it already holds is kept when the template is saved whole, though
/// its plugin has lost the grant: only a changed one is checked again (IOF-403).
#[tokio::test]
async fn a_template_saved_whole_keeps_an_attachment_whose_plugin_lost_the_grant() {
    let install = probed().await;
    let (status, _) = template(
        &install,
        json!({"name": "noted", "attachments": note("kept")}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    install
        .grant("probe", json!({"projects": [], "role": "operator"}))
        .await;

    let saved = install
        .ok(
            Method::PUT,
            "/v1/flag-templates/noted",
            Some(json!({"description": "Changed", "attachments": note("kept")})),
        )
        .await;
    assert_eq!(saved["description"], "Changed");
    assert_eq!(saved["attachments"][0]["value"], json!({"text": "kept"}));
    assert_eq!(saved["attachments"][0]["plugin_on"], false);

    // A changed one needs the grant, and one that breaks the schema is refused still.
    let body = Some(json!({"attachments": note("changed")}));
    install
        .refused(
            StatusCode::NOT_FOUND,
            Method::PUT,
            "/v1/flag-templates/noted",
            body,
        )
        .await;
}

/// A flag's own attachments go out in an export and come back in an import, and a value of
/// a flag or a template that its schema does not take is refused at its line (IOF-403).
#[tokio::test]
async fn an_export_and_an_import_carry_a_flags_attachments_held_to_their_schema() {
    let install = probed().await;
    install
        .ok(Method::PUT, NOTE, Some(json!({"text": "exported"})))
        .await;
    let exported = install.ok(Method::GET, "/v1/export", None).await;
    let radio = exported["flags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|flag| flag["name"] == "radio")
        .unwrap();
    assert_eq!(
        radio["attachments"],
        json!([{"plugin": "probe", "name": "note", "value": {"text": "exported"}}])
    );

    // Into a new project, the flag comes back with its attachment.
    install
        .ok(Method::POST, "/v1/projects", Some(json!({"name": "copy"})))
        .await;
    let mut grant = granted();
    grant["projects"] = json!(["default", "copy"]);
    install.grant("probe", grant).await;
    let (status, answer) = install
        .call(
            &install.root,
            "copy",
            Method::POST,
            "/v1/import",
            Some(exported.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (_, copied) = install
        .call(&install.root, "copy", Method::GET, "/v1/flags/radio", None)
        .await;
    assert_eq!(
        copied["attachments"][0]["value"],
        json!({"text": "exported"})
    );

    // An import changes one it names, and leaves alone one it does not name.
    let file = json!({"version": 1, "flags": [{"name": "radio", "attachments": [
        {"plugin": "probe", "name": "note", "value": {"text": "imported"}},
    ]}, {"name": "other"}]});
    install.ok(Method::POST, "/v1/import", Some(file)).await;
    assert_eq!(
        flag(&install, "radio").await["attachments"][0]["value"],
        json!({"text": "imported"})
    );
    // The import's one entry holds the change.
    let log = install.log("/v1/change-log?action=import&sort=-id").await;
    assert!(
        log[0].3.to_string().contains("set_flag_attachment"),
        "{log:?}"
    );
    let file = json!({"version": 1, "flags": [{"name": "radio"}]});
    install.ok(Method::POST, "/v1/import", Some(file)).await;
    assert_eq!(
        flag(&install, "radio").await["attachments"][0]["value"],
        json!({"text": "imported"})
    );

    let wrong = json!([{"plugin": "probe", "name": "note", "value": {"text": 3}}]);
    for file in [
        json!({"version": 1, "flags": [{"name": "radio", "attachments": wrong}]}),
        json!({"version": 1, "templates": [{"name": "t", "attachments": wrong}]}),
    ] {
        let (status, answer) = install
            .send(Method::POST, "/v1/import", Some(file.clone()))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{file}: {answer}");
        let error = answer["error"].as_str().unwrap();
        assert!(
            error.contains("the attachment \"note\" of the plugin \"probe\", which is refused"),
            "{error}"
        );
    }
    assert_eq!(
        flag(&install, "radio").await["attachments"][0]["value"],
        json!({"text": "imported"})
    );
}

/// The routes of one attachment of a template are for whoever manages templates, limited
/// neither to groups nor to owned flags (IOF-359, IOF-403).
#[tokio::test]
async fn only_an_unlimited_template_manager_sets_a_templates_attachment() {
    let install = probed().await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "lab"})))
        .await;
    let (status, _) = template(&install, json!({"name": "noted"})).await;
    assert_eq!(status, StatusCode::CREATED);
    let grouped = key(
        &install,
        "grouped",
        json!({"role": "admin", "groups": ["lab"]}),
    )
    .await;
    let own = key(&install, "own", json!({"role": "admin", "own_flags": true})).await;
    let operator = key(&install, "operator", json!({"role": "operator"})).await;
    let admin = key(&install, "admin", json!({"role": "admin"})).await;
    let path = "/v1/flag-templates/noted/attachments/probe/note";
    let body = Some(json!({"text": "x"}));
    for token in [&grouped, &own, &operator] {
        for method in [Method::PUT, Method::DELETE] {
            let (status, answer) = install
                .call(token, "default", method, path, body.clone())
                .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
        }
    }
    let (status, answer) = install
        .call(&admin, "default", Method::PUT, path, body)
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (status, answer) = install
        .call(&admin, "default", Method::DELETE, path, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

/// A template change applied to the flags made from it, a setting set off and limits
/// narrowed, leaves their attachments as they were (IOF-392, IOF-403).
#[tokio::test]
async fn applying_a_template_change_to_its_flags_leaves_their_attachments() {
    let install = probed().await;
    let (status, _) = template(
        &install,
        json!({"name": "noted", "attachments": note("given")}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    for name in ["one", "two"] {
        let made = json!({"name": name, "template": "noted"});
        let (status, answer) = install.send(Method::POST, "/v1/flags", Some(made)).await;
        assert_eq!(status, StatusCode::CREATED, "{answer}");
    }
    install
        .ok(
            Method::PUT,
            "/v1/flags/two/attachments/probe/note",
            Some(json!({"text": "its own"})),
        )
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/flag-templates/noted",
            Some(json!({"settings": {"all_devices": "off"},
                        "limits": {"firmware": [{"min": "2.0.0"}]},
                        "attachments": note("changed")})),
        )
        .await;

    let chosen = json!({"template": "noted", "state": "active"});
    let body = json!({"flags": chosen, "value": "off", "skip_set": true});
    install
        .ok(Method::POST, "/v1/flag-settings", Some(body))
        .await;
    let body = json!({"flags": chosen, "limits": {"firmware": [{"min": "2.0.0"}]}});
    install
        .ok(Method::POST, "/v1/flag-limits/narrowing", Some(body))
        .await;

    for (name, text) in [("one", "given"), ("two", "its own")] {
        let shown = flag(&install, name).await;
        assert_eq!(shown["settings"]["all_devices"], "off", "{name}");
        assert_eq!(
            shown["attachments"][0]["value"],
            json!({"text": text}),
            "{name}"
        );
    }
}
