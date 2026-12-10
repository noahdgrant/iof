//! A plugin declares the memory and time it needs, and installing takes no numbers
//! (IOF-241). See `design/plugins/v1.2.md`. The plugins are those of `server/plugins`,
//! which declare 64 MiB and 500 ms (the example) and 32 MiB and 5000 ms (the probe), and
//! `support/text.wat`, which declares 1 MiB and 1000 ms.

use std::time::Duration;

use axum::http::{Method, StatusCode};
use serde_json::json;

#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use support::{Install, MEMORY, TIMEOUT, component, options};

use iof_server::plugins::{Configured, Maximum};

fn text_plugin() -> Vec<u8> {
    wat::parse_str(include_str!("support/text.wat")).unwrap()
}

/// The text plugin that declares nothing, since its section has another name.
fn undeclaring_plugin() -> Vec<u8> {
    let text = include_str!("support/text.wat").replace("iof:plugin-needs", "something-else");
    wat::parse_str(text).unwrap()
}

#[tokio::test]
async fn a_plugin_installed_with_no_numbers_is_held_to_what_it_declares() {
    let install = Install::new().await;

    let made = install
        .install_declared("watch", &component("example"))
        .await;

    assert_eq!(made["memory_bytes"], 64 << 20);
    assert_eq!(made["call_timeout_ms"], 500);
    assert_eq!(
        made["declared"],
        json!({"memory_bytes": 67_108_864, "call_timeout_ms": 500})
    );
    // The component's own section, written by hand, is read as well.
    let text = install.install_declared("text", &text_plugin()).await;
    assert_eq!(
        text["declared"],
        json!({"memory_bytes": 1_048_576, "call_timeout_ms": 1000})
    );
}

/// The text plugin whose declaration has no name.
fn nameless_plugin() -> Vec<u8> {
    let text = include_str!("support/text.wat").replace("\\\"name\\\":\\\"example\\\",", "");
    wat::parse_str(text).unwrap()
}

#[tokio::test]
async fn a_plugin_installed_with_no_name_takes_the_name_it_declares() {
    let install = Install::new().await;
    let body = |component: &[u8]| {
        json!({"component": base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD, component)})
    };

    let made = install
        .ok(
            Method::POST,
            "/v1/plugins",
            Some(body(&component("rollout_schedules"))),
        )
        .await;
    // The component's own section, written by hand, names it as well.
    let text = install
        .ok(Method::POST, "/v1/plugins", Some(body(&text_plugin())))
        .await;

    assert_eq!(made["name"], "rollout-schedules");
    assert_eq!(text["name"], "example");
}

#[tokio::test]
async fn as_installs_a_second_copy_under_another_name_and_a_name_in_use_is_refused() {
    let install = Install::new().await;
    let example = component("example");
    let body = |name: Option<&str>| {
        json!({"name": name, "component": base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD, &example)})
    };
    let first = install
        .ok(Method::POST, "/v1/plugins", Some(body(None)))
        .await;

    let said = install
        .refused(
            StatusCode::CONFLICT,
            Method::POST,
            "/v1/plugins",
            Some(body(None)),
        )
        .await;
    let beside = install
        .ok(
            Method::POST,
            "/v1/plugins",
            Some(body(Some("example-beta"))),
        )
        .await;

    assert!(
        said.contains("a plugin named \"example\" is already installed"),
        "{said}"
    );
    assert!(said.contains(first["sha256"].as_str().unwrap()), "{said}");
    assert!(said.contains("--as <name>"), "{said}");
    assert_eq!(beside["name"], "example-beta");
    let listed = install.ok(Method::GET, "/v1/plugins", None).await;
    assert_eq!(listed["plugins"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_component_that_declares_no_name_is_refused_with_how_to_declare() {
    let install = Install::new().await;
    let body = json!({"component": base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD, nameless_plugin())});

    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::POST,
            "/v1/plugins",
            Some(body),
        )
        .await;

    assert!(
        said.contains("the section \"iof:plugin-needs\" is not read"),
        "{said}"
    );
    assert!(said.contains("missing field `name`"), "{said}");
    assert!(said.contains("\"name\":\"watch\""), "{said}");
}

#[tokio::test]
async fn an_override_holds_a_plugin_to_other_limits_and_leaving_it_out_returns_to_the_need() {
    let install = Install::new().await;
    let body = json!({
        "name": "watch",
        "component": base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            component("example"),
        ),
        "memory_bytes": 16 << 20,
    });
    let made = install.ok(Method::POST, "/v1/plugins", Some(body)).await;
    // One limit is overridden and the other is what it declares.
    assert_eq!(
        (
            made["memory_bytes"].clone(),
            made["call_timeout_ms"].clone()
        ),
        (json!(16 << 20), json!(500))
    );
    assert_eq!(made["declared"]["memory_bytes"], 64 << 20);

    install
        .ok(
            Method::PUT,
            "/v1/plugins/watch/limits",
            Some(json!({"call_timeout_ms": 2000})),
        )
        .await;
    let shown = install.show("watch").await;
    assert_eq!(
        (
            shown["memory_bytes"].clone(),
            shown["call_timeout_ms"].clone()
        ),
        (json!(64 << 20), json!(2000))
    );

    install
        .ok(Method::PUT, "/v1/plugins/watch/limits", Some(json!({})))
        .await;
    let shown = install.show("watch").await;
    assert_eq!(
        (
            shown["memory_bytes"].clone(),
            shown["call_timeout_ms"].clone()
        ),
        (shown["declared"]["memory_bytes"].clone(), json!(500))
    );
    // An override of nothing is refused.
    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            "/v1/plugins/watch/limits",
            Some(json!({"memory_bytes": 0})),
        )
        .await;
    assert_eq!(said, "memory_bytes and call_timeout_ms are above 0");
}

#[tokio::test]
async fn a_component_that_declares_nothing_is_refused_with_how_to_declare() {
    let install = Install::new().await;
    let body = |component: &[u8]| {
        json!({
            "name": "a",
            "component": base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD, component),
        })
    };

    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::POST,
            "/v1/plugins",
            Some(body(&undeclaring_plugin())),
        )
        .await;

    assert!(
        said.starts_with("the server can't run this plugin: it declares no name and no needs."),
        "{said}"
    );
    assert!(said.contains("iof:plugin-needs"), "{said}");
    assert!(said.contains("export! macro"), "{said}");
    // Overrides do not stand in for a declaration.
    let mut with_numbers = body(&undeclaring_plugin());
    with_numbers["memory_bytes"] = json!(MEMORY);
    with_numbers["call_timeout_ms"] = json!(TIMEOUT);
    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::POST,
            "/v1/plugins",
            Some(with_numbers),
        )
        .await;
    assert!(said.contains("it declares no name and no needs"), "{said}");
    assert_eq!(
        install.ok(Method::GET, "/v1/plugins", None).await["plugins"],
        json!([])
    );
}

#[tokio::test]
async fn a_plugin_whose_needs_or_override_pass_the_maximum_is_refused_at_install() {
    let install = Install::new().await;
    install
        .plugins
        .set_maximum(Maximum {
            memory_bytes: Some(32 << 20),
            call_timeout_ms: Some(1000),
        })
        .await
        .unwrap();
    let body = |component: &[u8], extra: serde_json::Value| {
        let mut body = json!({
            "name": "a",
            "component": base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD, component),
        });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    let refuse = |body: serde_json::Value| async {
        install
            .refused(
                StatusCode::BAD_REQUEST,
                Method::POST,
                "/v1/plugins",
                Some(body),
            )
            .await
    };

    // What it declares: the example declares 64 MiB.
    let said = refuse(body(&component("example"), json!({}))).await;
    assert_eq!(
        said,
        "the plugin's memory limit of 67108864 bytes, which it declares, passes this \
         install's maximum of 33554432 bytes"
    );
    // What was asked for.
    let said = refuse(body(&text_plugin(), json!({"call_timeout_ms": 1001}))).await;
    assert_eq!(
        said,
        "the plugin's call time limit of 1001 ms, which was asked for, passes this \
         install's maximum of 1000 ms"
    );
    // An override under the maximum makes a plugin that declares more acceptable.
    install
        .ok(
            Method::POST,
            "/v1/plugins",
            Some(body(
                &component("example"),
                json!({"memory_bytes": 32 << 20}),
            )),
        )
        .await;
    // At the maximum is allowed, and so is changing the limits to under it, not over.
    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            "/v1/plugins/a/limits",
            Some(json!({"memory_bytes": (32 << 20) + 1})),
        )
        .await;
    assert!(
        said.contains("passes this install's maximum of 33554432 bytes"),
        "{said}"
    );
    // Leaving the memory out returns to the 64 MiB it declares, which is over.
    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            "/v1/plugins/a/limits",
            Some(json!({})),
        )
        .await;
    assert!(said.contains("which it declares"), "{said}");
    assert_eq!(install.show("a").await["memory_bytes"], 32 << 20);
}

#[tokio::test]
async fn the_maximum_is_the_install_admins_and_is_recorded_in_the_installs_log() {
    let install = Install::new().await;
    let maximum = Maximum {
        memory_bytes: Some(1 << 30),
        call_timeout_ms: None,
    };

    install.plugins.set_maximum(maximum).await.unwrap();
    // Setting what is already set records nothing.
    install.plugins.set_maximum(maximum).await.unwrap();
    install
        .plugins
        .set_maximum(Maximum::default())
        .await
        .unwrap();

    let log = install.log("/v1/install/change-log").await;
    let entries: Vec<_> = log
        .iter()
        .filter(|entry| entry.2 == "set_plugin_maximum")
        .collect();
    assert_eq!(entries.len(), 2, "{log:?}");
    // The oldest is first.
    assert_eq!(entries[0].0, "configuration");
    assert_eq!(entries[0].1, "configuration");
    assert_eq!(
        entries[0].3,
        json!({"before": {"memory_bytes": null, "call_timeout_ms": null},
               "after": {"memory_bytes": 1u64 << 30, "call_timeout_ms": null}})
    );
    assert_eq!(
        entries[1].3,
        json!({"before": {"memory_bytes": 1u64 << 30, "call_timeout_ms": null},
               "after": {"memory_bytes": null, "call_timeout_ms": null}})
    );
}

#[tokio::test]
async fn the_configuration_file_installs_with_no_numbers_and_is_held_to_the_maximum() {
    let install = Install::new().await;
    let file = install.dir.path().join("watch.wasm");
    std::fs::write(&file, component("example")).unwrap();
    let entry = |memory: Option<u64>| Configured {
        name: Some("watch".to_owned()),
        file: Some(file.clone()),
        memory_bytes: memory,
        call_timeout_ms: None,
        enabled: None,
        ..Configured::default()
    };

    install.plugins.configure(&[entry(None)]).await.unwrap();
    let shown = install.show("watch").await;
    assert_eq!(shown["memory_bytes"], 64 << 20);
    assert_eq!(shown["call_timeout_ms"], 500);

    // An override is taken up, and dropping it returns to what the plugin declares.
    install
        .plugins
        .configure(&[entry(Some(16 << 20))])
        .await
        .unwrap();
    assert_eq!(install.show("watch").await["memory_bytes"], 16 << 20);
    install.plugins.configure(&[entry(None)]).await.unwrap();
    assert_eq!(install.show("watch").await["memory_bytes"], 64 << 20);

    // A maximum under what a new entry needs stops it from being applied. One installed
    // earlier keeps the limits it has until they are changed.
    install
        .plugins
        .set_maximum(Maximum {
            memory_bytes: Some(8 << 20),
            call_timeout_ms: None,
        })
        .await
        .unwrap();
    install.plugins.configure(&[entry(None)]).await.unwrap();
    assert_eq!(install.show("watch").await["memory_bytes"], 64 << 20);
    let another = Configured {
        name: Some("another".to_owned()),
        ..entry(None)
    };
    let said = install.plugins.configure(&[another]).await.unwrap_err();
    assert!(
        said.starts_with("the plugin \"another\": the plugin's memory limit of 67108864 bytes"),
        "{said}"
    );
    install
        .plugins
        .configure(&[entry(Some(8 << 20))])
        .await
        .unwrap();
    assert_eq!(install.show("watch").await["memory_bytes"], 8 << 20);
}

#[tokio::test]
async fn a_configuration_entry_with_no_name_takes_the_name_the_plugin_declares() {
    let install = Install::new().await;
    let file = install.dir.path().join("any-file-name.wasm");
    std::fs::write(&file, component("example")).unwrap();
    let entry = |name: Option<&str>| Configured {
        name: name.map(str::to_owned),
        file: Some(file.clone()),
        memory_bytes: None,
        call_timeout_ms: None,
        enabled: None,
        ..Configured::default()
    };

    install.plugins.configure(&[entry(None)]).await.unwrap();
    install
        .plugins
        .configure(&[entry(None), entry(Some("beta"))])
        .await
        .unwrap();

    assert_eq!(install.show("example").await["call_timeout_ms"], 500);
    assert_eq!(install.show("beta").await["call_timeout_ms"], 500);
    let said = install
        .plugins
        .configure(&[entry(None), entry(Some("example"))])
        .await
        .unwrap_err();
    assert!(
        said.contains("which another [[plugins]] entry has"),
        "{said}"
    );
}

#[tokio::test]
async fn a_hook_is_refused_for_a_declared_need_over_the_request_timeout() {
    let install = Install::with(options(Some(Duration::from_millis(400)))).await;
    // The example declares 500 ms, which is not under 400.
    install
        .install_declared("gate", &component("example"))
        .await;
    let hook = json!({"projects": ["default"], "decision_hook": {"on_no_answer": "deny"}});

    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::PUT,
            "/v1/plugins/gate/grant",
            Some(hook.clone()),
        )
        .await;
    assert_eq!(
        said,
        "a decision hook's call time limit is under the server's request timeout of 400 ms, \
         and this plugin's is 500 ms"
    );

    // Overriding the time under it lets it be a hook, and it is not a hook unless granted.
    install
        .ok(
            Method::PUT,
            "/v1/plugins/gate/limits",
            Some(json!({"call_timeout_ms": 399})),
        )
        .await;
    install.grant("gate", hook).await;
}

#[tokio::test]
async fn what_calls_used_is_shown_beside_the_limits_and_starts_again_when_limits_change() {
    let install = Install::new().await;
    install
        .install_declared("watch", &component("example"))
        .await;
    assert_eq!(
        install.show("watch").await["used"],
        json!({"peak_memory_bytes": 0, "slowest_call_ms": 0})
    );
    install.enable("watch", true).await;

    install.plugins.run_due().await;

    let used = install.show("watch").await["used"].clone();
    let peak = used["peak_memory_bytes"].as_u64().unwrap();
    // The example holds some memory, and under what it declared.
    assert!((1..=64 << 20).contains(&peak), "{used}");
    // A call that ran at all took at least a millisecond, and nothing near its limit.
    let slowest = used["slowest_call_ms"].as_u64().unwrap();
    assert!((1..500).contains(&slowest), "{used}");
    // The same figures are in the list.
    let listed = install.ok(Method::GET, "/v1/plugins", None).await;
    assert_eq!(listed["plugins"][0]["used"], used);

    // A change of limits starts the count again.
    install
        .ok(
            Method::PUT,
            "/v1/plugins/watch/limits",
            Some(json!({"memory_bytes": 32 << 20})),
        )
        .await;
    assert_eq!(
        install.show("watch").await["used"],
        json!({"peak_memory_bytes": 0, "slowest_call_ms": 0})
    );
}

#[tokio::test]
async fn a_plugin_stopped_for_a_limit_says_which_and_by_how_much() {
    let install = Install::new().await;
    let grant = json!({"projects": ["default"]});
    for (name, command, limits) in [
        ("fills", "memory", json!({"memory_bytes": 4 << 20})),
        ("loops", "loop", json!({"call_timeout_ms": 200})),
    ] {
        install.install_declared(name, &component("probe")).await;
        install
            .ok(
                Method::PUT,
                &format!("/v1/plugins/{name}/limits"),
                Some(limits),
            )
            .await;
        install.grant(name, grant.clone()).await;
        install.settings(name, json!({"on_start": command})).await;
        install.enable(name, true).await;
    }

    install.plugins.run_due().await;

    let fills = install.show("fills").await;
    assert_eq!(fills["state"], "failed");
    let said = fills["failure"]["reason"].as_str().unwrap();
    let by = said
        .strip_prefix("it passed its memory limit of 4194304 bytes by ")
        .and_then(|rest| rest.strip_suffix(" bytes"))
        .unwrap_or_else(|| panic!("{said}"));
    // By a whole number of bytes over, and at most what one growth asks for.
    assert!(
        (1..=64 << 20).contains(&by.parse::<u64>().unwrap()),
        "{said}"
    );
    // What it used before the limit stopped it is shown too.
    let peak = fills["used"]["peak_memory_bytes"].as_u64().unwrap();
    assert!(peak > 0 && peak <= 4 << 20, "{fills}");

    let loops = install.show("loops").await;
    assert_eq!(loops["state"], "failed");
    let said = loops["failure"]["reason"].as_str().unwrap();
    let by = said
        .strip_prefix("it ran past its time limit of 200 ms by ")
        .and_then(|rest| rest.strip_suffix(" ms"))
        .unwrap_or_else(|| panic!("{said}"));
    by.parse::<u64>().unwrap();
    let slowest = loops["used"]["slowest_call_ms"].as_u64().unwrap();
    assert!(slowest >= 200, "{loops}");
}
