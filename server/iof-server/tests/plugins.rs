//! Plugins: WebAssembly components the server runs in a sandbox (IOF-196 to IOF-208). See
//! `design/plugins.md`. The plugins are those of `server/plugins` and `support/text.wat`.

use axum::http::{Method, StatusCode};
use iof_server_test_support::database as test_database;
use serde_json::{Value, json};
use wiremock::{Mock, MockServer, ResponseTemplate, matchers};

#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::{
    Described, Install, MEMORY, NOW, Needs, TIMEOUT, component, options, text_plugin_describing,
};

fn text_plugin() -> Vec<u8> {
    wat::parse_str(include_str!("support/text.wat")).unwrap()
}

/// A grant of the default project with this role, and the flag events.
fn granted(role: &str) -> Value {
    json!({
        "projects": ["default"],
        "role": role,
        "events": ["flag.created", "flag.setting_set", "flag.disabled"],
        "storage_bytes": 65536,
    })
}

#[tokio::test]
async fn plugins_written_in_two_languages_load_and_run() {
    let install = Install::new().await;
    install
        .install("text", &text_plugin(), 1 << 20, TIMEOUT)
        .await;
    install
        .install("rust", &component("example"), MEMORY, TIMEOUT)
        .await;
    install.enable("text", true).await;
    install.enable("rust", true).await;

    install.plugins.run_due().await;

    let text = install.show("text").await;
    assert_eq!(text["summary"], "A plugin written in WebAssembly text");
    assert_eq!(text["state"], "running");
    assert_eq!(text["status"], json!([{"label": "wat", "value": "ran"}]));
    assert_eq!(install.show("rust").await["state"], "running");
    assert_eq!(install.status("rust", "events").await.as_deref(), Some("0"));
}

#[tokio::test]
async fn a_new_plugin_is_off_granted_nothing_and_describes_its_settings() {
    let install = Install::new().await;
    assert_eq!(
        install.ok(Method::GET, "/v1/plugins", None).await,
        json!({"plugins": []})
    );

    install
        .install("watch", &component("example"), MEMORY, TIMEOUT)
        .await;

    let shown = install.show("watch").await;
    assert_eq!(shown["enabled"], false);
    assert_eq!(shown["state"], "off");
    assert_eq!(shown["memory_bytes"], MEMORY);
    assert_eq!(shown["call_timeout_ms"], TIMEOUT);
    assert_eq!(shown["settings"], json!({}));
    assert_eq!(shown["installed_at"], NOW);
    assert_eq!(
        shown["grant"],
        json!({
            "projects": [], "role": null, "events": [],
            "storage_bytes": null, "clock": false, "hosts": [], "decision_hook": null,
            "field_source": null,
        })
    );
    let schema: Vec<(&str, &str)> = shown["settings_schema"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| {
            (
                field["name"].as_str().unwrap(),
                field["kind"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(schema, [("group", "text"), ("freeze", "boolean")]);
}

/// A plugin built for the interface of before would look for a flag that is disabled under
/// the name it had then and not see it, so it is not run.
/// The text plugin imports nothing of the server, so only what it declares tells what it was
/// built for. It answers `decide`, where one that does not know an event allows it.
#[tokio::test]
async fn a_plugin_built_for_an_earlier_interface_is_not_installed() {
    let install = Install::new().await;
    let current = "\\\"interface\\\":\\\"0.7.0\\\",";
    let declaring = |interface: &str| {
        let text = include_str!("support/text.wat");
        assert!(text.contains(current));
        let component = wat::parse_str(text.replace(current, interface)).unwrap();
        let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, component);
        Some(json!({"name": "watch", "component": encoded}))
    };

    for (interface, why) in [
        (
            "",
            "built for a version before 0.3.0 of the plugin interface",
        ),
        (
            "\\\"interface\\\":\\\"0.2.0\\\",",
            "built for version 0.2.0 of the plugin interface",
        ),
        (
            "\\\"interface\\\":\\\"0.3.0\\\",",
            "built for version 0.3.0 of the plugin interface",
        ),
        (
            "\\\"interface\\\":\\\"0.4.0\\\",",
            "built for version 0.4.0 of the plugin interface",
        ),
        (
            "\\\"interface\\\":\\\"0.5.0\\\",",
            "built for version 0.5.0 of the plugin interface",
        ),
        (
            "\\\"interface\\\":\\\"0.6.0\\\",",
            "built for version 0.6.0 of the plugin interface",
        ),
    ] {
        let said = install
            .refused(
                StatusCode::BAD_REQUEST,
                Method::POST,
                "/v1/plugins",
                declaring(interface),
            )
            .await;
        assert!(said.contains(why), "{said}");
    }
    install
        .ok(Method::POST, "/v1/plugins", declaring(current))
        .await;
}

#[tokio::test]
async fn installing_refuses_what_it_cannot_run() {
    let install = Install::new().await;
    let probe = component("probe");
    let post = |name: &str, component: &str, memory: u64, timeout: u64| {
        json!({"name": name, "component": component, "memory_bytes": memory,
               "call_timeout_ms": timeout})
    };
    let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &probe);
    let refusals = [
        (post("a", "!!", MEMORY, TIMEOUT), "component is not base64"),
        (
            post("a", "aGVsbG8=", MEMORY, TIMEOUT),
            "the server can't run this plugin",
        ),
        (
            post("a b", &encoded, MEMORY, TIMEOUT),
            "\"a b\" cannot name a plugin",
        ),
        (
            post("a", &encoded, 0, TIMEOUT),
            "memory_bytes and call_timeout_ms are above 0",
        ),
        (
            post("a", &encoded, MEMORY, 0),
            "memory_bytes and call_timeout_ms are above 0",
        ),
        (
            post("a", &encoded, 1024, TIMEOUT),
            "it passed its memory limit of 1024 bytes",
        ),
    ];
    for (body, sentence) in refusals {
        let said = install
            .refused(
                StatusCode::BAD_REQUEST,
                Method::POST,
                "/v1/plugins",
                Some(body),
            )
            .await;
        assert!(said.contains(sentence), "{said:?} lacks {sentence:?}");
    }
    install.install("a", &probe, MEMORY, TIMEOUT).await;
    let said = install
        .refused(
            StatusCode::CONFLICT,
            Method::POST,
            "/v1/plugins",
            Some(post("a", &encoded, MEMORY, TIMEOUT)),
        )
        .await;
    assert!(
        said.starts_with(
            "a plugin named \"a\" is already installed, from the component with sha256 "
        ) && said.contains("--as <name>"),
        "{said}"
    );
}

#[tokio::test]
async fn only_a_system_admin_manages_plugins() {
    let install = Install::new().await;
    install
        .install("a", &component("probe"), MEMORY, TIMEOUT)
        .await;
    let key = install
        .ok(
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "boss", "kind": "operator", "role": "project_admin"})),
        )
        .await;
    let admin = key["key"].as_str().unwrap().to_owned();
    for (method, path, body) in [
        (Method::GET, "/v1/plugins", None),
        (
            Method::POST,
            "/v1/plugins",
            Some(json!({"name": "b", "component": "", "memory_bytes": 1, "call_timeout_ms": 1})),
        ),
        (Method::GET, "/v1/plugins/a", None),
        (Method::DELETE, "/v1/plugins/a", None),
        (
            Method::PUT,
            "/v1/plugins/a/enabled",
            Some(json!({"enabled": true})),
        ),
        (Method::PUT, "/v1/plugins/a/grant", Some(json!({}))),
        (
            Method::PUT,
            "/v1/plugins/a/limits",
            Some(json!({"memory_bytes": 1, "call_timeout_ms": 1})),
        ),
        (
            Method::PUT,
            "/v1/plugins/a/settings",
            Some(json!({"settings": {}})),
        ),
    ] {
        let (status, answer) = install
            .call(&admin, "default", method.clone(), path, body)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {answer}");
        let (status, _) = install
            .call(&install.connector, "default", method.clone(), path, None)
            .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    assert_eq!(install.show("a").await["state"], "off");
}

#[tokio::test]
async fn every_change_to_a_plugin_is_in_the_installs_log() {
    let install = Install::new().await;
    install
        .install("a", &component("example"), MEMORY, TIMEOUT)
        .await;
    install.grant("a", json!({"projects": ["default"]})).await;
    install.settings("a", json!({"group": "beta"})).await;
    install
        .ok(
            Method::PUT,
            "/v1/plugins/a/limits",
            Some(json!({"memory_bytes": MEMORY, "call_timeout_ms": 5000})),
        )
        .await;
    install.enable("a", true).await;
    install.ok(Method::DELETE, "/v1/plugins/a", None).await;

    let log = install.log("/v1/install/change-log").await;
    let actions: Vec<&str> = log
        .iter()
        .map(|(_, _, action, _)| action.as_str())
        .collect();
    assert_eq!(
        actions,
        [
            "install_plugin",
            "set_plugin_grant",
            "set_plugin_settings",
            "set_plugin_limits",
            "set_plugin_enabled",
            "delete_plugin",
        ]
    );
    assert!(
        log.iter()
            .all(|(by, kind, ..)| by == "root" && kind == "key")
    );
    // A setting's value may be a token, so only its name is kept.
    assert_eq!(log[2].3, json!({"name": "a", "settings": ["group"]}));
    assert_eq!(log[4].3, json!({"name": "a", "enabled": true}));
    for path in ["/v1/plugins/a", "/v1/plugins/a/enabled"] {
        let method = if path.ends_with("enabled") {
            Method::PUT
        } else {
            Method::GET
        };
        let said = install
            .refused(
                StatusCode::NOT_FOUND,
                method,
                path,
                Some(json!({"enabled": true})),
            )
            .await;
        assert_eq!(said, "no plugin is named \"a\"");
    }
}

#[tokio::test]
async fn a_grant_names_only_what_the_install_has() {
    let install = Install::new().await;
    install
        .install("a", &component("probe"), MEMORY, TIMEOUT)
        .await;
    for (grant, sentence) in [
        (
            json!({"projects": ["nope"]}),
            "no project is named \"nope\"",
        ),
        (
            json!({"projects": ["default"], "role": "nope"}),
            "unknown variant `nope`",
        ),
        (json!({"level": "viewer"}), "unknown field `level`"),
        (json!({"groups": ["beta"]}), "unknown field `groups`"),
        (json!({"own_flags": true}), "unknown field `own_flags`"),
        (
            json!({"events": ["nope"]}),
            "\"nope\" is not an event; choose from flag.created",
        ),
        (json!({"storage_bytes": 0}), "storage is above 0 bytes"),
        (
            json!({"hosts": ["https://example.net"]}),
            "\"https://example.net\" is not a host or a host:port",
        ),
        (json!({"decision_hook": {}}), "on_no_answer"),
        (json!({"system_admin": true}), "system_admin"),
    ] {
        let said = install
            .refused(
                StatusCode::BAD_REQUEST,
                Method::PUT,
                "/v1/plugins/a/grant",
                Some(grant),
            )
            .await;
        assert!(said.contains(sentence), "{said:?} lacks {sentence:?}");
    }
    for (settings, sentence) in [
        (
            json!({"nope": "1"}),
            "the plugin \"a\" has no setting \"nope\"",
        ),
        (
            json!({"count": "many"}),
            "the setting \"count\" is a number, and \"many\" is not",
        ),
        (
            json!({"flag": "yes"}),
            "the setting \"flag\" is true or false, and \"yes\" is not",
        ),
    ] {
        let said = install
            .refused(
                StatusCode::BAD_REQUEST,
                Method::PUT,
                "/v1/plugins/a/settings",
                Some(json!({"settings": settings})),
            )
            .await;
        assert_eq!(said, sentence);
    }
}

#[tokio::test]
async fn a_plugin_calls_what_its_grant_allows_and_is_refused_the_rest() {
    let install = Install::new().await;
    install.flag("radio").await;
    let commands = "\
call default GET /v1/flags
call lab GET /v1/flags
call default PUT /v1/flags/radio/settings/all {\"value\":\"on\"}
call default POST /v1/flags {\"name\":\"gps\"}
call default GET /v1/plugins
call default POST /v1/projects {\"name\":\"mine\"}
call default GET /api/v1/flags
projects";
    install
        .probe("a", granted("viewer"), json!({"on_start": commands}))
        .await;

    install.plugins.run_due().await;

    let ran = install.ran("a").await;
    assert!(ran[0].starts_with("200 "), "{ran:?}");
    assert!(ran[0].contains("radio"));
    assert_eq!(
        ran[1],
        "not granted: the plugin is not granted the project \"lab\""
    );
    assert!(ran[2].starts_with("403 "), "{ran:?}");
    assert!(ran[3].starts_with("403 "), "{ran:?}");
    assert!(ran[4].starts_with("403 "), "{ran:?}");
    assert!(ran[5].starts_with("403 "), "{ran:?}");
    assert_eq!(ran[6], "failed: an operation's path starts /v1/");
    assert_eq!(ran[7], "default");
    let flags = install.ok(Method::GET, "/v1/flags", None).await;
    assert_eq!(flags["flags"].as_array().unwrap().len(), 1, "{flags}");

    // As a project admin the same change is made, under the plugin's name.
    install.grant("a", granted("project_admin")).await;
    install.plugins.run_due().await;
    assert!(install.ran("a").await[2].starts_with("204 "));
    let by_a: Vec<(String, String)> = install
        .log("/v1/change-log")
        .await
        .into_iter()
        .filter(|entry| entry.0 == "a")
        .map(|entry| (entry.1, entry.2))
        .collect();
    let plugin = |action: &str| ("plugin".to_owned(), action.to_owned());
    assert_eq!(by_a, [plugin("set_setting"), plugin("create_flag")]);
}

#[tokio::test]
async fn a_project_admin_plugin_manages_no_keys_people_teams_webhooks_or_hooks() {
    let install = Install::new().await;
    let commands = r#"call default POST /v1/keys {"name":"mine","kind":"operator","role":"project_admin"}
call default GET /v1/keys
call default GET /v1/people
call default PUT /v1/people/1/access {"role":"viewer"}
call default POST /v1/teams {"name":"t"}
call default GET /v1/webhooks
call default POST /v1/webhooks {"url":"https://hooks.example.net","events":["flag.disabled"]}
call default GET /v1/decision-hooks
call default POST /v1/decision-hooks {"url":"https://decide.example.net","timeout_ms":1000,"on_no_answer":"deny"}
call default POST /v1/groups {"name":"g"}"#;
    install
        .probe("a", granted("project_admin"), json!({"on_start": commands}))
        .await;

    install.plugins.run_due().await;

    let ran = install.ran("a").await;
    let (refused, made) = ran.split_at(ran.len() - 1);
    for line in refused {
        assert!(line.starts_with("403 "), "{ran:?}");
        assert!(
            line.contains(
                r#"the plugin \"a\" can't manage keys, people, teams, webhooks or decision hooks: no plugin does, whatever its role"#
            ),
            "{line}"
        );
    }
    // It is a project admin in all else.
    assert!(made[0].starts_with("201 "), "{ran:?}");
    let keys = install.ok(Method::GET, "/v1/keys", None).await;
    assert!(
        keys["keys"]
            .as_array()
            .unwrap()
            .iter()
            .all(|key| key["name"] != "mine"),
        "{keys}"
    );
}

#[tokio::test]
async fn an_editor_plugin_changes_only_the_flags_it_owns() {
    let install = Install::new().await;
    install.flag("radio").await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    let commands = "\
call default POST /v1/flags {\"name\":\"gps\"}
call default PUT /v1/flags/gps/settings/groups/beta {\"value\":\"on\"}
call default PUT /v1/flags/gps/settings/all {\"value\":\"on\"}
call default PUT /v1/flags/radio/settings/all {\"value\":\"on\"}";
    install
        .probe("a", granted("editor"), json!({"on_start": commands}))
        .await;

    install.plugins.run_due().await;

    let ran = install.ran("a").await;
    let statuses: Vec<&str> = ran.iter().map(|line| &line[..3]).collect();
    assert_eq!(statuses, ["201", "204", "204", "403"], "{ran:?}");
    assert!(
        ran[3].contains(
            r#"this needs ownership of the flag \"radio\", and the plugin \"a\" is an editor"#
        ),
        "{ran:?}"
    );
    let id = install.show("a").await["id"].as_i64().unwrap();
    let owners = |flags: Value| flags["flags"][0]["owners"].clone();
    let flags = install.ok(Method::GET, "/v1/flags", None).await;
    assert_eq!(
        owners(flags),
        json!([{"kind": "plugin", "id": id, "name": "a"}])
    );

    install.ok(Method::DELETE, "/v1/plugins/a", None).await;
    let flags = install.ok(Method::GET, "/v1/flags", None).await;
    assert_eq!(owners(flags), json!([]));
}

#[tokio::test]
async fn nothing_of_the_machine_is_the_plugins_without_a_grant() {
    let install = Install::new().await;
    let commands = "\
set k v
get k
keys
now
wall
timer t 1
emit default hello {}
fetch GET http://127.0.0.1:1/
file /etc/hostname
env
connect 127.0.0.1:1";
    install
        .probe("a", json!({}), json!({"on_start": commands}))
        .await;

    install.plugins.run_due().await;

    let ran = install.ran("a").await;
    let expected = [
        "not granted: the plugin is not granted storage",
        "not granted: the plugin is not granted storage",
        "not granted: the plugin is not granted storage",
        "not granted: the plugin is not granted a clock and timers",
        "0",
        "not granted: the plugin is not granted a clock and timers",
        "not granted: the plugin is not granted the project \"default\"",
        "not granted: the plugin is not granted the host 127.0.0.1:1",
    ];
    assert_eq!(ran[..8], expected, "{ran:?}");
    assert!(ran[8].starts_with("Err("), "{ran:?}");
    assert_eq!(ran[9], "0");
    assert!(ran[10].starts_with("Err("), "{ran:?}");
}

#[tokio::test]
async fn a_granted_clock_storage_and_timers_work() {
    let install = Install::new().await;
    // 2 + 3 bytes are kept, and 2 more would pass the 5 granted.
    let commands = "\
set ab cde
get ab
set f g
set ab xyz
keys
delete ab
get ab
now
timer later 60000
timer never 60000
cancel never";
    install
        .probe(
            "a",
            json!({"storage_bytes": 5, "clock": true}),
            json!({"on_start": commands, "on_timer": "now"}),
        )
        .await;
    install.plugins.run_due().await;
    let now = format!("ok {NOW}");
    assert_eq!(
        install.ran("a").await,
        [
            "ok",
            "ok cde",
            "failed: this would pass the plugin's storage of 5 bytes",
            "ok",
            "ok ab",
            "ok",
            "ok none",
            now.as_str(),
            "ok",
            "ok",
            "ok",
        ]
    );
}

#[tokio::test]
async fn a_timer_runs_once_when_it_is_due() {
    let install = Install::new().await;
    install
        .probe(
            "a",
            json!({"storage_bytes": 65536, "clock": true}),
            json!({"on_start": "timer later 60000", "on_timer": "now"}),
        )
        .await;
    install.plugins.run_due().await;

    install.advance(59_999);
    install.plugins.run_due().await;
    assert_eq!(install.status("a", "timer").await, None);

    install.advance(1);
    install.plugins.run_due().await;
    assert_eq!(install.status("a", "timer").await.as_deref(), Some("later"));
    assert_eq!(install.ran("a").await, [format!("ok {}", NOW + 60_000)]);

    install.advance(600_000);
    install.plugins.run_due().await;
    assert_eq!(install.ran("a").await, [format!("ok {}", NOW + 60_000)]);
}

#[tokio::test]
async fn a_request_reaches_a_granted_host_and_follows_nowhere_else() {
    let other = MockServer::start().await;
    let server = MockServer::start().await;
    Mock::given(matchers::path("/hello"))
        .and(matchers::header("x-probe", "1"))
        .and(matchers::header(
            "host",
            server.address().to_string().as_str(),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string("hi"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(matchers::path("/away"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", format!("{}/x", other.uri())),
        )
        .expect(1)
        .mount(&server)
        .await;
    let install = Install::new().await;
    let commands = format!(
        "fetch POST {0}/hello body\nfetch GET {0}/away\nfetch GET {1}/x\n\
         fetch GET ftp://127.0.0.1/\nfetch GET http://u:p@127.0.0.1/",
        server.uri(),
        other.uri()
    );
    let host = server.address().to_string();
    install
        .probe(
            "a",
            json!({"hosts": [host], "storage_bytes": 65536}),
            json!({"on_start": commands}),
        )
        .await;

    install.plugins.run_due().await;

    let ran = install.ran("a").await;
    assert_eq!(ran[0], "ok 200 hi");
    assert_eq!(ran[1], "ok 302 ");
    assert_eq!(
        ran[2],
        format!(
            "not granted: the plugin is not granted the host {}",
            other.address()
        )
    );
    assert_eq!(ran[3], "failed: a request is http or https");
    assert_eq!(ran[4], "failed: a URL can't hold a user name or a password");
    assert!(other.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_answer_longer_than_the_memory_limit_is_not_read() {
    let server = MockServer::start().await;
    Mock::given(matchers::any())
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'a'; 4 << 20]))
        .mount(&server)
        .await;
    let install = Install::new().await;
    install
        .install("a", &component("probe"), 2 << 20, TIMEOUT)
        .await;
    install
        .grant("a", json!({"hosts": ["127.0.0.1"], "storage_bytes": 65536}))
        .await;
    install
        .settings(
            "a",
            json!({"on_start": format!("fetch GET {}/", server.uri())}),
        )
        .await;
    install.enable("a", true).await;
    install.plugins.run_due().await;

    assert_eq!(
        install.ran("a").await,
        ["failed: the answer is longer than the plugin's memory limit"]
    );
}

#[tokio::test]
async fn events_reach_the_plugins_that_chose_them_in_their_projects() {
    let install = Install::new().await;
    let storing = json!({"projects": ["lab"], "events": ["flag.created"], "storage_bytes": 65536});
    install.probe("a", storing, json!({})).await;
    install.plugins.run_due().await;

    // Of the other project.
    install.flag("radio").await;
    install.plugins.run_due().await;
    assert_eq!(install.status("a", "events").await, None);

    let (status, _) = install
        .call(
            &install.root,
            "lab",
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "gps"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    install.plugins.run_due().await;
    let heard = install.status("a", "events").await.unwrap();
    assert!(
        heard.starts_with("flag.created lab {") && heard.contains("\"gps\""),
        "{heard}"
    );
    assert_eq!(heard.lines().count(), 1);

    // Delivered once.
    install.plugins.run_due().await;
    assert_eq!(
        install.status("a", "events").await.unwrap().lines().count(),
        1
    );
}

#[tokio::test]
async fn a_plugin_hears_of_a_device_s_first_check_in_and_not_its_next() {
    let install = Install::new().await;
    let grant = json!({"projects": ["default"], "events": ["device.first_check_in"], "storage_bytes": 65536});
    install.probe("a", grant, json!({})).await;
    install.plugins.run_due().await;

    install.check_in().await;
    install.check_in().await;
    install.plugins.run_due().await;

    assert_eq!(
        install.status("a", "events").await.as_deref(),
        Some("device.first_check_in default {\"device\":\"dev-1\"}\n")
    );
}

#[tokio::test]
async fn a_plugins_own_events_reach_webhooks_and_other_plugins_but_not_itself() {
    let install = Install::new().await;
    install
        .ok(
            Method::POST,
            "/v1/webhooks",
            Some(json!({"url": "http://127.0.0.1:9/", "events": ["plugin"]})),
        )
        .await;
    let grant = json!({
        "projects": ["default"], "role": "project_admin", "events": ["plugin", "flag.created"],
        "storage_bytes": 65536,
    });
    install.probe("listener", grant.clone(), json!({})).await;
    let commands = "\
call default POST /v1/flags {\"name\":\"gps\"}
emit default step {\"n\":1}
emit default bad/name {}
emit default step nonsense";
    install
        .probe("sender", grant, json!({"on_start": commands}))
        .await;

    install.plugins.run_due().await;
    install.plugins.run_due().await;

    let ran = install.ran("sender").await;
    assert_eq!(ran[1], "ok");
    assert!(ran[2].starts_with("failed: an event's name"), "{ran:?}");
    assert!(ran[3].starts_with("failed: not JSON"), "{ran:?}");
    assert_eq!(install.status("sender", "events").await, None);
    let heard = install.status("listener", "events").await.unwrap();
    let types: Vec<&str> = heard
        .lines()
        .map(|line| line.split(' ').next().unwrap())
        .collect();
    assert_eq!(types, ["flag.created", "plugin.sender.step"]);
    let queued: Vec<String> = sqlx::query_scalar("SELECT type FROM webhook_deliveries")
        .fetch_all(install.pool.raw())
        .await
        .unwrap();
    assert_eq!(queued, ["plugin.sender.step"]);
}

#[tokio::test]
async fn a_plugin_that_crashes_loops_or_fills_its_memory_is_stopped_and_check_ins_go_on() {
    let install = Install::new().await;
    install.flag("radio").await;
    let grant =
        json!({"projects": ["default"], "role": "project_admin", "events": ["flag.created"]});
    let cases = [
        ("panics", "panic out of cheese", TIMEOUT, "it trapped"),
        ("errs", "error no good", TIMEOUT, "no good"),
        ("loops", "loop", 500, "it ran past its time limit of 500 ms"),
        (
            "sleeps",
            "sleep",
            500,
            "it ran past its time limit of 500 ms",
        ),
        (
            "fills",
            "memory",
            TIMEOUT,
            "it passed its memory limit of 33554432 bytes",
        ),
    ];
    for (name, command, timeout, _) in cases {
        install
            .install(name, &component("probe"), MEMORY, timeout)
            .await;
        install.grant(name, grant.clone()).await;
        install.settings(name, json!({"on_event": command})).await;
        install.enable(name, true).await;
    }
    install.plugins.run_due().await;
    // Two events, so that one would be left to run after the failure.
    install.flag("one").await;
    install.flag("two").await;
    let before = install.log("/v1/change-log").await;

    tokio::join!(install.plugins.run_due(), install.check_in());

    for (name, _, _, reason) in cases {
        let shown = install.show(name).await;
        assert_eq!(shown["state"], "failed", "{name}: {shown}");
        let said = shown["failure"]["reason"].as_str().unwrap();
        assert!(said.contains(reason), "{name}: {said:?} lacks {reason:?}");
        assert_eq!(shown["failure"]["at"], NOW);
        assert_eq!(shown["status"], json!([]));
    }
    assert!(
        install.show("panics").await["failure"]["reason"]
            .as_str()
            .unwrap()
            .contains("out of cheese")
    );
    install.check_in().await;
    // A failure makes no change (IOF-203).
    assert_eq!(install.log("/v1/change-log").await, before);
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM plugin_events")
        .fetch_one(install.pool.raw())
        .await
        .unwrap();
    assert_eq!(waiting, 0);

    // It stays failed after a restart, and runs again once turned on again.
    let again = install.restarted().await;
    again.plugins.run_due().await;
    assert_eq!(again.show("panics").await["state"], "failed");
    again.enable("panics", true).await;
    again.plugins.run_due().await;
    assert_eq!(again.show("panics").await["state"], "running");
}

#[tokio::test]
async fn the_operator_sets_the_limits_a_plugin_is_held_to() {
    let install = Install::new().await;
    install
        .install("a", &component("probe"), 2 << 20, TIMEOUT)
        .await;
    install.settings("a", json!({"on_start": "memory"})).await;
    install.enable("a", true).await;
    install.plugins.run_due().await;
    let said = install.show("a").await["failure"]["reason"].to_string();
    assert!(
        said.contains("it passed its memory limit of 2097152 bytes by "),
        "{said}"
    );

    install
        .ok(
            Method::PUT,
            "/v1/plugins/a/limits",
            Some(json!({"memory_bytes": 4 << 20, "call_timeout_ms": TIMEOUT})),
        )
        .await;
    assert_eq!(install.show("a").await["state"], "running");
    install.plugins.run_due().await;
    let said = install.show("a").await["failure"]["reason"].to_string();
    assert!(
        said.contains("it passed its memory limit of 4194304 bytes by "),
        "{said}"
    );
}

#[tokio::test]
async fn a_plugin_turned_off_does_nothing() {
    let install = Install::new().await;
    let mut grant = granted("project_admin");
    grant["clock"] = json!(true);
    install
        .probe(
            "a",
            grant,
            json!({
                "on_start": "timer later 1",
                "on_event": "call default POST /v1/flags {\"name\":\"made\"}",
                "on_timer": "call default POST /v1/flags {\"name\":\"timed\"}",
            }),
        )
        .await;
    install.plugins.run_due().await;
    install.flag("radio").await;

    install.enable("a", false).await;
    install.advance(10);
    install.flag("gps").await;
    install.plugins.run_due().await;

    assert_eq!(install.show("a").await["state"], "off");
    let flags = install.ok(Method::GET, "/v1/flags", None).await;
    assert_eq!(flags["flags"].as_array().unwrap().len(), 2, "{flags}");
    install.check_in().await;

    // What was waiting is gone; the next event is delivered.
    install.enable("a", true).await;
    install.plugins.run_due().await;
    let flags = install.ok(Method::GET, "/v1/flags", None).await;
    assert_eq!(flags["flags"].as_array().unwrap().len(), 2, "{flags}");
}

#[tokio::test]
async fn a_plugin_decision_hook_allows_and_denies() {
    let install = Install::new().await;
    install.flag("radio").await;
    install
        .install("gate", &component("example"), MEMORY, TIMEOUT)
        .await;
    install
        .grant(
            "gate",
            json!({"projects": ["default"], "decision_hook": {"on_no_answer": "allow"}}),
        )
        .await;
    install.enable("gate", true).await;
    // The project's admins see it among the hooks, with how long a change waits for it.
    let listed = install.ok(Method::GET, "/v1/decision-hooks", None).await;
    assert_eq!(
        listed["plugins"],
        json!([{"plugin": "gate", "timeout_ms": TIMEOUT, "on_no_answer": "allow"}])
    );

    assert_eq!(
        install.set_all("radio", "on").await.0,
        StatusCode::NO_CONTENT
    );

    install.settings("gate", json!({"freeze": "true"})).await;
    // A change that can only turn a flag off is not asked about.
    assert_eq!(
        install.set_all("radio", "off").await.0,
        StatusCode::NO_CONTENT
    );
    let (status, answer) = install.set_all("radio", "on").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        answer["error"],
        "the decision hook of the plugin \"gate\" denied the change: changes are frozen"
    );
    let log = install.log("/v1/change-log").await;
    let (by, _, action, detail) = log.last().unwrap();
    assert_eq!((by.as_str(), action.as_str()), ("root", "deny_change"));
    assert_eq!(
        detail["hooks"],
        json!([{"plugin": "gate", "reason": "changes are frozen"}])
    );
}

#[tokio::test]
async fn a_failed_hook_plugin_leaves_each_change_to_its_rule() {
    for (rule, expected) in [
        ("deny", StatusCode::FORBIDDEN),
        ("allow", StatusCode::NO_CONTENT),
    ] {
        let install = Install::new().await;
        install.flag("radio").await;
        let grant = json!({"projects": ["default"], "decision_hook": {"on_no_answer": rule}});
        install
            .probe("gate", grant, json!({"on_decide": "panic no"}))
            .await;

        // The change it fails on, and one made while it stays stopped.
        for round in ["fails", "stays stopped"] {
            // Off is never asked about, and makes the next "on" a change that is.
            assert_eq!(
                install.set_all("radio", "off").await.0,
                StatusCode::NO_CONTENT
            );
            let (status, answer) = install.set_all("radio", "on").await;
            assert_eq!(status, expected, "{rule} {round}: {answer}");
            if rule == "deny" {
                let said = answer["error"].as_str().unwrap();
                assert!(
                    said.starts_with(
                        "the decision hook of the plugin \"gate\" gave no decision (the plugin has failed: it trapped"
                    ) && said.ends_with("), and its rule for that is to deny"),
                    "{said}"
                );
            }
            assert_eq!(install.show("gate").await["state"], "failed");
        }
        let log = install.log("/v1/change-log").await;
        let action = if rule == "deny" {
            "deny_change"
        } else {
            "hook_unanswered"
        };
        assert_eq!(log.iter().filter(|entry| entry.2 == action).count(), 2);

        // Turned off, it is a hook no more, and the log says so.
        install.enable("gate", false).await;
        install.set_all("radio", "off").await;
        let (status, answer) = install.set_all("radio", "on").await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{answer}");
        let hooks: Vec<(String, Value)> = install
            .log("/v1/change-log")
            .await
            .into_iter()
            .filter(|entry| entry.2.ends_with("_plugin_hook"))
            .map(|entry| (entry.2, entry.3))
            .collect();
        assert_eq!(
            hooks,
            [
                (
                    "add_plugin_hook".to_owned(),
                    json!({"plugin": "gate", "on_no_answer": rule})
                ),
                ("remove_plugin_hook".to_owned(), json!({"plugin": "gate"})),
            ]
        );
    }
}

#[tokio::test]
async fn a_decision_may_only_read() {
    let install = Install::new().await;
    install.flag("radio").await;
    let mut grant = granted("project_admin");
    grant["clock"] = json!(true);
    grant["decision_hook"] = json!({"on_no_answer": "deny"});
    // A short answer, since a denial's reason is cut to 500 characters.
    let commands = "\
call default GET /v1/devices
call default POST /v1/flags {\"name\":\"gps\"}
set k v
timer t 1
emit default step {}
deny seen";
    install
        .probe("gate", grant, json!({"on_decide": commands}))
        .await;

    let (status, answer) = install.set_all("radio", "on").await;

    assert_eq!(status, StatusCode::FORBIDDEN);
    let said = answer["error"].as_str().unwrap();
    assert!(said.contains("denied the change: 200 "), "{said}");
    // Writing storage, a timer, an event and a flag.
    assert_eq!(
        said.matches("not granted: a decision may only read")
            .count(),
        4,
        "{said}"
    );
    assert!(said.ends_with("; seen"), "{said}");
    assert_eq!(install.show("gate").await["state"], "running");
    let flags = install.ok(Method::GET, "/v1/flags", None).await;
    assert_eq!(flags["flags"].as_array().unwrap().len(), 1, "{flags}");
}

#[tokio::test]
async fn a_plugins_change_goes_through_the_decision_hooks_its_own_included() {
    let install = Install::new().await;
    install.flag("radio").await;
    let mut grant = granted("project_admin");
    grant["decision_hook"] = json!({"on_no_answer": "deny"});
    install
        .probe(
            "a",
            grant,
            json!({
                "on_start": "call default PUT /v1/flags/radio/settings/all {\"value\":\"on\"}",
                "on_decide": "deny not today",
            }),
        )
        .await;

    install.plugins.run_due().await;

    let ran = install.ran("a").await;
    assert!(
        ran[0].starts_with("403 ") && ran[0].contains("not today"),
        "{ran:?}"
    );
    let log = install.log("/v1/change-log").await;
    let (by, kind, action, _) = log.last().unwrap();
    assert_eq!(
        (by.as_str(), kind.as_str(), action.as_str()),
        ("a", "plugin", "deny_change")
    );
}

#[tokio::test]
async fn a_hooks_time_limit_is_under_the_request_timeout() {
    let install = Install::with(options(Some(std::time::Duration::from_secs(10)))).await;
    install
        .install("a", &component("probe"), MEMORY, TIMEOUT)
        .await;
    let sentence = |ms: u64| {
        format!(
            "a decision hook's call time limit is under the server's request timeout of 10000 \
             ms, and this plugin's is {ms} ms"
        )
    };
    let grant = json!({"projects": ["default"], "decision_hook": {"on_no_answer": "deny"}});
    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            "/v1/plugins/a/grant",
            Some(grant.clone()),
        )
        .await;
    assert_eq!(said, sentence(TIMEOUT));

    install
        .ok(
            Method::PUT,
            "/v1/plugins/a/limits",
            Some(json!({"memory_bytes": MEMORY, "call_timeout_ms": 9999})),
        )
        .await;
    install.grant("a", grant).await;
    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            "/v1/plugins/a/limits",
            Some(json!({"memory_bytes": MEMORY, "call_timeout_ms": 10000})),
        )
        .await;
    assert_eq!(said, sentence(10000));
}

#[tokio::test]
async fn the_example_receives_events_acts_in_its_grant_and_is_refused_outside_it() {
    let install = Install::new().await;
    install.flag("radio").await;
    // A device, in the group the example asks for reports.
    install.check_in().await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/groups/beta/devices",
            Some(json!({"devices": ["dev-1"]})),
        )
        .await;
    install
        .install("watch", &component("example"), MEMORY, TIMEOUT)
        .await;
    install.grant("watch", granted("project_admin")).await;
    install.settings("watch", json!({"group": "beta"})).await;
    install.enable("watch", true).await;
    install.plugins.run_due().await;

    install
        .ok(Method::PUT, "/v1/flags/radio/disable", None)
        .await;
    install.plugins.run_due().await;

    assert_eq!(
        install.status("watch", "events").await.as_deref(),
        Some("1")
    );
    assert_eq!(
        install.status("watch", "last event").await.as_deref(),
        Some("flag.disabled")
    );
    let asked = |log: Vec<(String, String, String, Value)>| {
        log.into_iter()
            .filter(|entry| entry.2 == "request_full_report")
            .map(|entry| (entry.0, entry.1))
            .collect::<Vec<_>>()
    };
    let by_watch = [("watch".to_owned(), "plugin".to_owned())];
    assert_eq!(asked(install.log("/v1/change-log").await), by_watch);

    // A viewer may not ask a device for a report.
    install.grant("watch", granted("viewer")).await;
    install.plugins.run_due().await;
    install
        .ok(Method::DELETE, "/v1/flags/radio/disable", None)
        .await;
    install
        .ok(Method::PUT, "/v1/flags/radio/disable", None)
        .await;
    install.plugins.run_due().await;
    assert_eq!(asked(install.log("/v1/change-log").await), by_watch);
    assert_eq!(install.show("watch").await["state"], "running");
}

#[tokio::test]
async fn the_configuration_file_installs_and_turns_plugins_on_and_off() {
    use iof_server::plugins::Configured;

    let install = Install::new().await;
    let file = install.dir.path().join("plugin.wasm");
    std::fs::write(&file, component("probe")).unwrap();
    let entry = |memory: u64, enabled: Option<bool>| Configured {
        name: Some("a".to_owned()),
        file: Some(file.clone()),
        memory_bytes: Some(memory),
        call_timeout_ms: Some(TIMEOUT),
        enabled,
        ..Configured::default()
    };

    // Left out, a new plugin is off.
    install
        .plugins
        .configure(&[entry(MEMORY, None)])
        .await
        .unwrap();
    assert_eq!(install.show("a").await["state"], "off");

    install
        .plugins
        .configure(&[entry(MEMORY, Some(true))])
        .await
        .unwrap();
    assert_eq!(install.show("a").await["state"], "running");

    // Left out, it stays as it was last set. New limits and a new file are taken up.
    install.grant("a", json!({"projects": ["default"]})).await;
    std::fs::write(&file, component("example")).unwrap();
    install
        .plugins
        .configure(&[entry(MEMORY / 2, None)])
        .await
        .unwrap();
    let shown = install.show("a").await;
    assert_eq!(shown["state"], "running");
    assert_eq!(shown["memory_bytes"], MEMORY / 2);
    assert_eq!(shown["grant"]["projects"], json!(["default"]));
    assert_eq!(shown["settings_schema"][0]["name"], "group");

    install
        .plugins
        .configure(&[entry(MEMORY / 2, Some(false))])
        .await
        .unwrap();
    assert_eq!(install.show("a").await["state"], "off");
    let by_configuration: Vec<String> = install
        .log("/v1/install/change-log")
        .await
        .into_iter()
        .filter(|entry| entry.1 == "configuration")
        .map(|entry| entry.2)
        .collect();
    assert_eq!(
        by_configuration,
        [
            "install_plugin",
            "set_plugin_enabled",
            "upgrade_plugin",
            "set_plugin_limits",
            "set_plugin_enabled",
        ]
    );

    let missing = Configured {
        file: Some(install.dir.path().join("no.wasm")),
        ..entry(MEMORY, None)
    };
    let said = install.plugins.configure(&[missing]).await.unwrap_err();
    assert!(said.starts_with("the plugin \"a\": cannot read "), "{said}");
}

/// A decision hook that holds its one answer, `allow`, until the test sends on the second
/// channel. The first says that it was asked.
async fn held_hook() -> (
    String,
    tokio::sync::oneshot::Receiver<()>,
    tokio::sync::oneshot::Sender<()>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let (asked, was_asked) = tokio::sync::oneshot::channel();
    let (answer, may_answer) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = [0u8; 4096];
        let read = stream.read(&mut request).await.unwrap();
        assert!(read > 0);
        asked.send(()).unwrap();
        may_answer.await.unwrap();
        let body = "{\"allow\":true}";
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).await.unwrap();
    });
    (url, was_asked, answer)
}

#[tokio::test]
async fn a_plugin_turned_off_during_a_call_changes_nothing_more() {
    let install = Install::new().await;
    install.flag("radio").await;
    let (url, was_asked, answer) = held_hook().await;
    install
        .ok(
            Method::POST,
            "/v1/decision-hooks",
            Some(json!({"url": url, "timeout_ms": 60_000, "on_no_answer": "deny"})),
        )
        .await;
    let commands = "\
call default PUT /v1/flags/radio/settings/all {\"value\":\"on\"}
call default POST /v1/flags {\"name\":\"after\"}
set k v";
    install
        .probe("a", granted("project_admin"), json!({"on_start": commands}))
        .await;
    let running = tokio::spawn({
        let plugins = install.plugins.clone();
        async move { plugins.run_due().await }
    });
    was_asked.await.unwrap();

    install.enable("a", false).await;
    answer.send(()).unwrap();
    running.await.unwrap();

    let flags = install.ok(Method::GET, "/v1/flags", None).await;
    assert_eq!(flags["flags"].as_array().unwrap().len(), 1, "{flags}");
    assert_eq!(flags["flags"][0]["settings"]["all_devices"], Value::Null);
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM plugin_storage")
        .fetch_one(install.pool.raw())
        .await
        .unwrap();
    assert_eq!(stored, 0);
    assert_eq!(install.show("a").await["state"], "off");
}

#[tokio::test]
async fn a_plugin_with_no_role_calls_nothing_and_joins_no_team() {
    let install = Install::new().await;
    let commands = "\
call default GET /v1/flags
call default GET /v1/devices
call default POST /v1/flags {\"name\":\"gps\"}";
    let grant = json!({"projects": ["default"], "storage_bytes": 65536});
    install
        .probe("a", grant, json!({"on_start": commands}))
        .await;

    install.plugins.run_due().await;

    let ran = install.ran("a").await;
    assert!(ran.iter().all(|line| line.starts_with("403 ")), "{ran:?}");
    let team = install
        .ok(Method::POST, "/v1/teams", Some(json!({"name": "t"})))
        .await;
    let id = install.show("a").await["id"].clone();
    let path = format!("/v1/teams/{}/members", team["id"]);
    install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            &path,
            Some(json!({"members": [{"kind": "plugin", "id": id}]})),
        )
        .await;
}

#[tokio::test]
async fn a_plugin_that_fails_on_a_timer_is_shown_failed() {
    let install = Install::new().await;
    let grant = json!({"storage_bytes": 65536, "clock": true});
    let settings = json!({"on_start": "timer later 1000", "on_timer": "panic late"});
    install.probe("a", grant, settings).await;
    install.plugins.run_due().await;

    install.advance(1_000);
    install.plugins.run_due().await;

    let shown = install.show("a").await;
    assert_eq!(shown["state"], "failed", "{shown}");
    let reason = shown["failure"]["reason"].as_str().unwrap();
    assert!(reason.contains("late"), "{reason}");
}

// Actions: what an operator asks of a plugin, held to what the action needs (IOF-236).

/// A key of the default project with this role.
async fn key(install: &Install, name: &str, role: &str) -> String {
    let body = json!({"name": name, "kind": "operator", "role": role});
    let made = install.ok(Method::POST, "/v1/keys", Some(body)).await;
    made["key"].as_str().unwrap().to_owned()
}

async fn act(
    install: &Install,
    token: &str,
    project: &str,
    action: &str,
    body: Value,
) -> (StatusCode, Value) {
    let path = format!("/v1/plugins/watch/actions/{action}");
    install
        .call(token, project, Method::POST, &path, Some(body))
        .await
}

/// The probe as `watch`, granted the default project and on.
async fn watching(install: &Install) {
    install.probe("watch", granted("viewer"), json!({})).await;
    install.flag("radio").await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
}

#[tokio::test]
async fn an_action_is_described_and_answered_for_an_operator_the_project_lets_in() {
    let install = Install::new().await;
    watching(&install).await;
    let viewer = key(&install, "eve", "viewer").await;

    let shown = install.show("watch").await;
    let described: Vec<_> = shown["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| {
            json!({"name": action["name"], "needs": action["needs"],
                   "applies_to": action["applies_to"], "changes": action["changes"]})
        })
        .collect();
    assert_eq!(
        described,
        [
            json!({"name": "look", "needs": "reading", "applies_to": "project",
                   "changes": false}),
            json!({"name": "change", "needs": "setting_a_flag", "applies_to": "project",
                   "changes": true}),
            json!({"name": "tune", "needs": "setting_a_flag", "applies_to": "flag",
                   "changes": true}),
            json!({"name": "places", "needs": "reading", "applies_to": "project",
                   "changes": false}),
            json!({"name": "regroup", "needs": "managing_groups", "applies_to": "project",
                   "changes": true}),
        ]
    );
    assert_eq!(
        shown["actions"][2]["input"]["properties"]["speed"],
        json!({"type": "string", "title": "Speed", "enum": ["slow", "fast"], "default": "slow"})
    );
    assert_eq!(
        shown["actions"][0]["result"]["properties"]["ran"]["items"],
        json!({"type": "string"})
    );
    let (status, answer) = act(&install, &viewer, "default", "look", json!({"n": 1})).await;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        answer,
        json!({"action": "look", "project": "default", "by": "eve", "by_kind": "key",
               "body": {"n": 1}})
    );
}

#[tokio::test]
async fn an_action_is_refused_to_a_caller_without_what_it_needs() {
    let install = Install::new().await;
    watching(&install).await;
    let viewer = key(&install, "eve", "viewer").await;
    let editor = key(&install, "bea", "editor").await;
    let operator = key(&install, "oli", "project_admin").await;
    let change = |flag: &str, group: Option<&str>| json!({"flag": flag, "group": group});
    let (status, answer) = install
        .call(
            &editor,
            "default",
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "gps"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{answer}");

    // A viewer reads and sets nothing.
    let (status, answer) = act(
        &install,
        &viewer,
        "default",
        "change",
        change("radio", None),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert!(answer["error"].as_str().unwrap().contains("flags.set"));
    // An editor sets only a flag it owns.
    let (status, answer) = act(
        &install,
        &editor,
        "default",
        "change",
        change("radio", None),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(
        answer["error"],
        "this needs ownership of the flag \"radio\", and the key \"bea\" is an editor, who \
         changes only the flags they or their teams own"
    );
    let (status, _) = act(
        &install,
        &editor,
        "default",
        "change",
        change("gps", Some("beta")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // Neither manages groups, which decide what every flag reaches.
    for token in [&viewer, &editor] {
        let (status, answer) = act(&install, token, "default", "regroup", json!({})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
        assert!(
            answer["error"].as_str().unwrap().contains("groups.manage"),
            "{answer}"
        );
    }
    // A connector's key has no role.
    let (status, _) = act(&install, &install.connector, "default", "look", json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // An action that names no flag is about every flag, so it needs a project admin.
    let (status, answer) = act(&install, &editor, "default", "change", json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert_eq!(
        answer["error"],
        "this needs a project admin, and the key \"bea\" is an editor"
    );
    // Nothing missing: a flag, a group, or the flag's name, and no group without a flag.
    for (body, expected) in [
        (change("nope", None), StatusCode::NOT_FOUND),
        (change("radio", Some("nope")), StatusCode::NOT_FOUND),
        (json!({"flag": 3}), StatusCode::BAD_REQUEST),
        (json!({"group": "beta"}), StatusCode::BAD_REQUEST),
        (
            json!({"flag": "radio", "group": 3}),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (status, answer) = act(&install, &operator, "default", "change", body).await;
        assert_eq!(status, expected, "{answer}");
    }
    // Only the action that sets a flag is in the change log, under the operator's name.
    let (status, _) = act(
        &install,
        &operator,
        "default",
        "change",
        change("radio", None),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let log = install.log("/v1/change-log").await;
    let acted: Vec<_> = log
        .iter()
        .filter(|(_, _, action, _)| action == "plugin_action")
        .map(|(by, kind, _, detail)| (by.as_str(), kind.as_str(), detail.clone()))
        .collect();
    assert_eq!(
        acted,
        [
            (
                "bea",
                "key",
                json!({"plugin": "watch", "action": "change", "flag": "gps",
                                  "group": "beta"})
            ),
            (
                "oli",
                "key",
                json!({"plugin": "watch", "action": "change", "flag": "radio",
                                  "group": null})
            ),
        ]
    );
}

#[tokio::test]
async fn an_action_is_not_there_for_a_plugin_that_is_off_or_not_in_the_project() {
    let install = Install::new().await;
    watching(&install).await;
    let operator = key(&install, "oli", "project_admin").await;

    let (status, _) = act(&install, &operator, "default", "nope", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // The project header names a project the plugin is not granted.
    let (status, _) = act(&install, &install.root, "lab", "look", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    install.enable("watch", false).await;
    let (status, _) = act(&install, &operator, "default", "look", json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = install
        .call(
            &operator,
            "default",
            Method::POST,
            "/v1/plugins/none/actions/look",
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_plugin_that_refuses_an_action_goes_on_and_one_that_crashes_is_stopped() {
    let install = Install::new().await;
    watching(&install).await;
    install.plugins.run_due().await;
    let operator = key(&install, "oli", "project_admin").await;

    let (status, answer) = act(
        &install,
        &operator,
        "default",
        "look",
        json!({"refuse": "no"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(answer["error"], "no");
    assert_eq!(install.show("watch").await["state"], "running");

    let (status, answer) = act(&install, &operator, "default", "look", json!({"crash": 1})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    let shown = install.show("watch").await;
    assert_eq!(shown["state"], "failed");
    assert!(
        shown["failure"]["reason"]
            .as_str()
            .unwrap()
            .contains("asked to crash")
    );
    // Stopped, so it answers no more, and check-ins go on.
    let (status, answer) = act(&install, &operator, "default", "look", json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(answer["error"].as_str().unwrap().contains("has failed"));
    install.check_in().await;
}

#[tokio::test]
async fn an_answer_that_is_not_json_stops_the_plugin() {
    let install = Install::new().await;
    watching(&install).await;
    install.plugins.run_due().await;
    let operator = key(&install, "oli", "project_admin").await;

    let (status, answer) = act(
        &install,
        &operator,
        "default",
        "look",
        json!({"not_json": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    let shown = install.show("watch").await;
    assert_eq!(shown["state"], "failed");
    assert!(
        shown["failure"]["reason"]
            .as_str()
            .unwrap()
            .contains("not JSON")
    );
    let (status, answer) = act(&install, &operator, "default", "look", json!({})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(answer["error"].as_str().unwrap().contains("has failed"));
}

/// Renames a project as the system admin.
async fn rename(install: &Install, from: &str, to: &str) {
    let path = format!("/v1/projects/{from}/name");
    let (status, answer) = install
        .call(
            &install.root,
            from,
            Method::PUT,
            &path,
            Some(json!({"name": to})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

/// What tells whether the plugin was started again.
async fn generation(install: &Install) -> (i64, i64) {
    sqlx::query_as("SELECT generation, started FROM plugins")
        .fetch_one(install.pool.raw())
        .await
        .unwrap()
}

/// A rename is no event for a plugin: its grant, its keys in the project and the events
/// waiting for it follow the new name, and it is not started again (IOF-386).
#[tokio::test]
async fn a_renamed_projects_grant_keys_and_waiting_events_go_with_it() {
    let install = Install::new().await;
    let grant = json!({"projects": ["lab"], "events": ["flag.created"], "storage_bytes": 65536});
    let on_event = "projects\npget prod k\npget lab k\nget w";
    install
        .probe(
            "a",
            grant,
            json!({"on_start": "pset lab k in-lab\nset w everywhere", "on_event": on_event}),
        )
        .await;
    install.plugins.run_due().await;
    assert_eq!(install.ran("a").await, ["ok", "ok"]);
    let (status, _) = install
        .call(
            &install.root,
            "lab",
            Method::POST,
            "/v1/flags",
            Some(json!({"name": "gps"})),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let before = generation(&install).await;

    rename(&install, "lab", "prod").await;

    let shown = install.show("a").await;
    assert_eq!(shown["grant"]["projects"], json!(["prod"]));
    assert_eq!(shown["state"], "running");
    install.plugins.run_due().await;
    assert_eq!(generation(&install).await, before);
    let heard = install.status("a", "events").await.unwrap();
    assert!(heard.starts_with("flag.created prod {"), "{heard}");
    assert_eq!(
        install.ran("a").await,
        [
            "prod",
            "ok in-lab",
            "not granted: the plugin is not granted the project \"lab\"",
            "ok everywhere",
        ]
    );

    // A new project of the old name holds nothing of the renamed one's.
    install
        .ok(Method::POST, "/v1/projects", Some(json!({"name": "lab"})))
        .await;
    install
        .grant(
            "a",
            json!({"projects": ["prod", "lab"], "storage_bytes": 65536}),
        )
        .await;
    install
        .settings(
            "a",
            json!({"on_start": "pkeys lab\npget lab k\npkeys prod\nkeys"}),
        )
        .await;
    install.plugins.run_due().await;
    assert_eq!(
        install.ran("a").await,
        ["ok", "ok none", "ok k", "ok events,ran,w"]
    );
}

/// A call names a project as it was when the call began, and still acts in it once it is
/// renamed (IOF-386).
#[tokio::test]
async fn a_call_that_began_before_a_rename_acts_in_the_renamed_project() {
    let install = Install::new().await;
    let in_lab = |method: Method, path: &'static str, body: Value| {
        let install = &install;
        async move {
            let (status, answer) = install
                .call(&install.root, "lab", method, path, Some(body))
                .await;
            assert!(status.is_success(), "{path}: {status} {answer}");
        }
    };
    in_lab(Method::POST, "/v1/flags", json!({"name": "radio"})).await;
    in_lab(
        Method::POST,
        "/v1/webhooks",
        json!({"url": "http://127.0.0.1:9/", "events": ["plugin"]}),
    )
    .await;
    let (url, was_asked, answer) = held_hook().await;
    in_lab(
        Method::POST,
        "/v1/decision-hooks",
        json!({"url": url, "timeout_ms": 60_000, "on_no_answer": "deny"}),
    )
    .await;
    let commands = "\
call lab PUT /v1/flags/radio/settings/all {\"value\":\"on\"}
call lab POST /v1/flags {\"name\":\"after\"}
emit lab done {}
pset lab k v
projects";
    let grant = json!({"projects": ["lab"], "role": "project_admin", "storage_bytes": 65536});
    install
        .probe("a", grant, json!({"on_start": commands}))
        .await;
    let running = tokio::spawn({
        let plugins = install.plugins.clone();
        async move { plugins.run_due().await }
    });
    was_asked.await.unwrap();

    rename(&install, "lab", "prod").await;
    answer.send(()).unwrap();
    running.await.unwrap();

    // The PUT was under way when the project was renamed, and is refused, as a person's or
    // a key's would be. What the call asks after the rename acts in the renamed project.
    let ran = install.ran("a").await;
    assert_eq!(
        ran[0],
        "401 {\"error\":\"the plugin was turned off or changed, or its project renamed, \
         while its change was decided\"}"
    );
    assert!(ran[1].starts_with("201 "), "{ran:?}");
    assert_eq!(ran[2..], ["ok", "ok", "lab"]);
    let delivered: Vec<String> = sqlx::query_scalar("SELECT body FROM webhook_deliveries")
        .fetch_all(install.pool.raw())
        .await
        .unwrap();
    assert_eq!(delivered.len(), 1, "{delivered:?}");
    let delivered: Value = serde_json::from_str(&delivered[0]).unwrap();
    assert_eq!(delivered["type"], "plugin.a.done");
    assert_eq!(delivered["project"], "prod");
    let (status, flags) = install
        .call(&install.root, "prod", Method::GET, "/v1/flags", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = flags["flags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|flag| flag["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"after"), "{flags}");
    let held: Option<String> =
        sqlx::query_scalar("SELECT project FROM plugin_storage WHERE key = 'k'")
            .fetch_one(install.pool.raw())
            .await
            .unwrap();
    assert_eq!(held.as_deref(), Some("prod"));
}

/// Only the keys the plugin can reach count against its storage: those of the install and of
/// the projects it is granted. A project's keys are kept while it isn't granted, and come back
/// when it is again (IOF-200).
#[tokio::test]
async fn keys_of_a_project_the_plugin_is_no_longer_granted_do_not_count() {
    let install = Install::new().await;
    // "k" and 30 bytes: 31 of the 40.
    let full = "pset lab k 012345678901234567890123456789";
    install
        .probe(
            "a",
            json!({"projects": ["default", "lab"], "storage_bytes": 40}),
            json!({"on_start": format!("{full}\npset default k 0123456789")}),
        )
        .await;
    install.plugins.run_due().await;
    let ran = install.ran("a").await;
    assert_eq!(ran[0], "ok");
    assert!(ran[1].contains("40 bytes"), "{ran:?}");

    install
        .grant("a", json!({"projects": ["default"], "storage_bytes": 40}))
        .await;
    install
        .settings(
            "a",
            json!({"on_start": "pset default k 0123456789\nset w 0123456789\npget lab k"}),
        )
        .await;
    install.plugins.run_due().await;
    assert_eq!(
        install.ran("a").await,
        [
            "ok",
            "ok",
            "not granted: the plugin is not granted the project \"lab\"",
        ]
    );

    // Granted again, the project's key is there, and counts.
    install
        .grant(
            "a",
            json!({"projects": ["default", "lab"], "storage_bytes": 40}),
        )
        .await;
    install
        .settings("a", json!({"on_start": "pget lab k\nset x 0"}))
        .await;
    install.plugins.run_due().await;
    let ran = install.ran("a").await;
    assert_eq!(ran[0], "ok 012345678901234567890123456789");
    assert!(ran[1].contains("40 bytes"), "{ran:?}");
}

/// Each action of each plugin on in the project, with all it says of itself, for any
/// operator of the project (IOF-393).
#[tokio::test]
async fn the_actions_of_the_plugins_on_in_a_project_are_listed_for_its_operators() {
    let install = Install::new().await;
    watching(&install).await;
    let viewer = key(&install, "eve", "viewer").await;

    let listed = |token: String, project: &'static str| {
        let install = &install;
        async move {
            let (status, answer) = install
                .call(&token, project, Method::GET, "/v1/plugin-actions", None)
                .await;
            assert_eq!(status, StatusCode::OK, "{answer}");
            answer["actions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|action| {
                    format!(
                        "{}/{}",
                        action["plugin"].as_str().unwrap(),
                        action["name"].as_str().unwrap()
                    )
                })
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        listed(viewer.clone(), "default").await,
        [
            "watch/look",
            "watch/change",
            "watch/tune",
            "watch/places",
            "watch/regroup"
        ]
    );
    let (_, answer) = install
        .call(&viewer, "default", Method::GET, "/v1/plugin-actions", None)
        .await;
    let tune = &answer["actions"][2];
    assert_eq!(tune["applies_to"], "flag");
    assert_eq!(tune["input"]["required"], json!(["flag", "count"]));
    // Not in a project it is not granted, and not to a key with no role in the project.
    assert!(listed(install.root.clone(), "lab").await.is_empty());
    let none = key(&install, "nan", "viewer").await;
    sqlx::query("UPDATE api_keys SET role = NULL WHERE name = 'nan'")
        .execute(&mut *test_database::connection(&install.pool).await)
        .await
        .unwrap();
    let (status, answer) = install
        .call(&none, "default", Method::GET, "/v1/plugin-actions", None)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    assert!(answer.get("actions").is_none(), "{answer}");
    // Not once it is off.
    install.enable("watch", false).await;
    assert!(listed(viewer, "default").await.is_empty());
}

/// A string's choices name a reading action of the same plugin, which the server checks
/// at install and lists as the plugin described it (IOF-393).
#[tokio::test]
async fn a_strings_choices_name_a_reading_action_of_the_plugin_checked_at_install() {
    let install = Install::new().await;
    let naming = |name: &str| Described {
        name: "pick",
        needs: Needs::SettingAFlag,
        changes: true,
        input: json!({"type": "object", "properties": {"kind": {"type": "string",
            "iof-choices": {"action": name, "list": "kinds", "value": "id",
                            "label": "name"}}}}),
    };
    let lister = |needs, changes, input: Value| Described {
        name: "kinds",
        needs,
        changes,
        input,
    };
    let installing = |actions: &[Described]| {
        let component = text_plugin_describing("text", actions);
        let encoded = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, component);
        Some(json!({"name": "text", "component": encoded}))
    };
    let any = json!({"type": "object"});
    let needing = json!({"type": "object", "required": ["n"],
                         "properties": {"n": {"type": "integer"}}});
    for (actions, why) in [
        (
            vec![naming("gone"), lister(Needs::Reading, false, any.clone())],
            "which it does not describe",
        ),
        (
            vec![
                naming("kinds"),
                lister(Needs::SettingAFlag, false, any.clone()),
            ],
            "which needs more than reading",
        ),
        (
            vec![naming("kinds"), lister(Needs::Reading, true, any.clone())],
            "which says it changes something",
        ),
        (
            vec![naming("kinds"), lister(Needs::Reading, false, needing)],
            "which needs an input property",
        ),
    ] {
        let said = install
            .refused(
                StatusCode::BAD_REQUEST,
                Method::POST,
                "/v1/plugins",
                installing(&actions),
            )
            .await;
        assert!(
            said.contains(&format!(
                "it describes the action \"pick\", whose \"kind\" takes its choices from \
                 \"{}\", {why}",
                actions[0].input["properties"]["kind"]["iof-choices"]["action"]
                    .as_str()
                    .unwrap()
            )),
            "{said}"
        );
    }
    install
        .ok(
            Method::POST,
            "/v1/plugins",
            installing(&[naming("kinds"), lister(Needs::Reading, false, any)]),
        )
        .await;
    assert_eq!(
        install.show("text").await["actions"][0]["input"]["properties"]["kind"]["iof-choices"],
        json!({"action": "kinds", "list": "kinds", "value": "id", "label": "name"})
    );

    // Listed for the project as the plugin described it.
    watching(&install).await;
    let viewer = key(&install, "eve", "viewer").await;
    let (status, answer) = install
        .call(&viewer, "default", Method::GET, "/v1/plugin-actions", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        answer["actions"][2]["input"]["properties"]["place"],
        json!({"type": "string", "title": "Place", "iof-choices": {"action": "places",
               "list": "places", "value": "id", "label": "name"}})
    );
}

/// The choices are what the reading action answers the caller, and the server does not hold
/// a value to them: the plugin decides what it knows (IOF-393).
#[tokio::test]
async fn a_choice_list_is_what_the_caller_reads_and_a_value_outside_it_reaches_the_plugin() {
    let install = Install::new().await;
    install
        .probe("watch", granted("project_admin"), json!({}))
        .await;
    install.flag("radio").await;
    install
        .ok(Method::POST, "/v1/groups", Some(json!({"name": "beta"})))
        .await;
    install.plugins.run_due().await;
    let everyone = key(&install, "oli", "project_admin").await;

    let (status, answer) = act(&install, &everyone, "default", "places", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(
        answer,
        json!({"places": [{"id": "everywhere", "name": "Everywhere"}]})
    );

    let body = json!({"flag": "radio", "count": 1, "place": "nowhere"});
    let (status, answer) = act(&install, &everyone, "default", "tune", body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["body"], body);
}

/// The server holds a body to the action's input, so the plugin is not called with one
/// that does not match (IOF-394).
#[tokio::test]
async fn a_body_that_does_not_match_the_actions_input_is_refused_before_the_plugin_is_called() {
    let install = Install::new().await;
    install
        .probe(
            "watch",
            granted("project_admin"),
            json!({"on_act": "panic called"}),
        )
        .await;
    install.flag("radio").await;
    install.plugins.run_due().await;
    let operator = key(&install, "oli", "project_admin").await;

    for (body, said) in [
        (json!({"flag": "radio"}), "\"count\" is required"),
        (
            json!({"flag": "radio", "count": "3"}),
            "\"count\" is an integer",
        ),
        (
            json!({"flag": "radio", "count": 3, "speed": "warp"}),
            "\"speed\" is one of",
        ),
        (
            json!({"flag": "radio", "count": 3, "steps": [{"wait_seconds": 1}]}),
            "\"steps[0].percent\" is required",
        ),
        (json!({"count": 3}), "\"flag\" is required"),
    ] {
        let (status, answer) = act(&install, &operator, "default", "tune", body.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {answer}");
        let error = answer["error"].as_str().unwrap();
        assert!(error.contains(said), "{body}: {error}");
    }
    // Had it been called it would have failed.
    assert_eq!(install.show("watch").await["state"], "running");
    let (status, answer) = act(
        &install,
        &operator,
        "default",
        "tune",
        json!({"flag": "radio", "count": 3, "group": null, "tags": ["a"],
               "steps": [{"percent": 5}]}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{answer}");
    assert_eq!(install.show("watch").await["state"], "failed");
}

/// An action that says it changes nothing is refused each change it tries, and is refused
/// itself, though the plugin goes on (IOF-395).
#[tokio::test]
async fn an_action_that_says_it_changes_nothing_and_tries_to_is_refused_and_changes_nothing() {
    let install = Install::new().await;
    install
        .probe("watch", granted("project_admin"), json!({}))
        .await;
    install.flag("radio").await;
    install.plugins.run_due().await;
    let operator = key(&install, "oli", "project_admin").await;
    let acting = |commands: &str| {
        let install = &install;
        let commands = commands.to_owned();
        async move {
            install.settings("watch", json!({"on_act": commands})).await;
            install.plugins.run_due().await;
        }
    };

    for change in [
        "set kept yes",
        "delete kept",
        "pset default kept yes",
        "pdelete default kept",
        "emit default noted {}",
        r#"call default POST /v1/groups {"name":"made"}"#,
        "timer later 60000",
        "cancel later",
    ] {
        acting(change).await;
        let (status, answer) = act(&install, &operator, "default", "look", json!({})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{change}: {answer}");
        let error = answer["error"].as_str().unwrap();
        assert!(
            error.contains("says it changes nothing"),
            "{change}: {error}"
        );
        assert_eq!(install.show("watch").await["state"], "running");
    }
    // Nothing was kept or made, and reading is still allowed.
    acting("get kept\npget default kept\ncall default GET /v1/groups").await;
    let (status, answer) = act(&install, &operator, "default", "look", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["ran"][0], "ok none");
    assert_eq!(answer["ran"][1], "ok none");
    let groups = answer["ran"][2].as_str().unwrap();
    assert!(
        groups.starts_with("200") && !groups.contains("made"),
        "{answer}"
    );
    // What the plugin says of itself is not kept after such an action.
    sqlx::query("UPDATE plugins SET status = '[]' WHERE name = 'watch'")
        .execute(&mut *test_database::connection(&install.pool).await)
        .await
        .unwrap();
    let (status, answer) = act(&install, &operator, "default", "look", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(install.show("watch").await["status"], json!([]));
    // An action that says it changes things may, and what the plugin says is kept.
    acting("set kept yes").await;
    let (status, answer) = act(&install, &operator, "default", "change", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["ran"], json!(["ok"]));
    assert_ne!(install.show("watch").await["status"], json!([]));
}

/// An action that says it changes nothing may read from a granted host, with GET or HEAD,
/// and is refused any other request there, which never leaves the server (IOF-395).
#[tokio::test]
async fn an_action_that_says_it_changes_nothing_only_reads_from_another_host() {
    let server = MockServer::start().await;
    Mock::given(matchers::method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("hi"))
        .mount(&server)
        .await;
    Mock::given(matchers::method("HEAD"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let install = Install::new().await;
    let mut grant = granted("project_admin");
    grant["hosts"] = json!([server.address().to_string()]);
    install.probe("watch", grant, json!({})).await;
    install.plugins.run_due().await;
    let operator = key(&install, "oli", "project_admin").await;

    for method in ["POST", "PUT", "PATCH", "DELETE"] {
        let commands = format!("fetch {method} {}/hit body", server.uri());
        install.settings("watch", json!({"on_act": commands})).await;
        install.plugins.run_due().await;
        let (status, answer) = act(&install, &operator, "default", "look", json!({})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{method}: {answer}");
        let error = answer["error"].as_str().unwrap();
        assert!(
            error.contains("says it changes nothing"),
            "{method}: {error}"
        );
        assert_eq!(install.show("watch").await["state"], "running");
    }
    assert!(server.received_requests().await.unwrap().is_empty());

    let commands = format!("fetch GET {0}/read\nfetch HEAD {0}/read", server.uri());
    install.settings("watch", json!({"on_act": commands})).await;
    install.plugins.run_due().await;
    let (status, answer) = act(&install, &operator, "default", "look", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["ran"], json!(["ok 200 hi", "ok 200 "]));
    // An action that says it changes things may send anything to the host.
    let commands = format!("fetch POST {}/hit body", server.uri());
    install.settings("watch", json!({"on_act": commands})).await;
    install.plugins.run_due().await;
    let (status, answer) = act(&install, &operator, "default", "change", json!({})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["ran"], json!(["ok 404 "]));
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn a_plugin_that_loops_on_storage_is_stopped_near_its_limit() {
    let install = Install::new().await;
    let grant = json!({"projects": ["default"], "role": "viewer",
                       "events": ["flag.created"], "storage_bytes": 65536});
    install
        .install("reader", &component("probe"), MEMORY, 200)
        .await;
    install.grant("reader", grant).await;
    install
        .settings("reader", json!({"on_event": "get-forever key"}))
        .await;
    install.enable("reader", true).await;
    install.plugins.run_due().await;
    install.flag("radio").await;

    let started = std::time::Instant::now();
    install.plugins.run_due().await;

    // What it waits on the server is excused up to its limit again, and no more.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    let shown = install.show("reader").await;
    assert_eq!(shown["state"], "failed", "{shown}");
    let said = shown["failure"]["reason"].as_str().unwrap();
    assert!(
        said.contains("it ran past its time limit of 200 ms"),
        "{said}"
    );
}
