//! Installing a plugin from a repository's release and updating it (IOF-303, IOF-305,
//! IOF-311, IOF-313). See `design/plugin-sources/v1.md`. The forge is a fake one, its
//! assets are on a local HTTPS server, and the keys are made for each test.

use iof_server_test_support::database as test_database;
use std::sync::{Arc, OnceLock};

use axum::http::{Method, StatusCode};
use iof_server::plugins::github::Github;
use iof_server::plugins::{Configured, Options};
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "support/forge.rs"]
mod forge;
use iof_server_test_support::source;
#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use forge::{FakeForge, Published};
use source::{Publisher, Source, sha256};
use support::{Described, Install, Needs, component, options, text_plugin_describing};

/// The probe plugin, which declares the name `probe`.
fn probe() -> &'static [u8] {
    static BUILT: OnceLock<Vec<u8>> = OnceLock::new();
    BUILT.get_or_init(|| component("probe"))
}

/// The example plugin, which declares the name `example`.
fn example() -> &'static [u8] {
    static BUILT: OnceLock<Vec<u8>> = OnceLock::new();
    BUILT.get_or_init(|| component("example"))
}

/// The probe plugin with a higher declared need of `limit`: the first digit of the number
/// raised by one, wherever it is written, so the component's sections keep their lengths.
fn needing_more(limit: &str) -> Vec<u8> {
    let mut component = probe().to_vec();
    let field = format!("\"{limit}\":");
    let digits: Vec<usize> = (0..component.len())
        .filter(|&at| component[at..].starts_with(field.as_bytes()))
        .map(|at| at + field.len())
        .collect();
    assert!(!digits.is_empty());
    for at in digits {
        assert!((b'1'..=b'8').contains(&component[at]));
        component[at] += 1;
    }
    component
}

/// The probe plugin with other bytes, as a newer build of it has: it ends in a custom
/// section that nothing reads.
fn newer() -> Vec<u8> {
    let mut component = probe().to_vec();
    component.extend_from_slice(&[0, 4, 3, b'n', b'e', b'w']);
    component
}

fn with(source: &Source, forge: &Arc<FakeForge>) -> Options {
    let mut options = options(None);
    options.sources.roots = vec![source.root.clone()];
    options.sources.forge = forge.clone();
    options
}

struct World {
    source: Source,
    forge: Arc<FakeForge>,
    acme: Publisher,
    install: Install,
}

impl World {
    async fn new() -> Self {
        let source = Source::start();
        let forge = FakeForge::new();
        let acme = Publisher::new();
        let install = Install::with(with(&source, &forge)).await;
        trust(&install, "acme", &acme).await;
        Self {
            source,
            forge,
            acme,
            install,
        }
    }

    /// Releases `component` as the probe plugin of `acme/watch`, signed by `publisher`.
    fn release_by(&self, publisher: &Publisher, version: &str, component: &[u8]) {
        self.forge.release(
            &self.source,
            "acme/watch",
            &format!("v{version}"),
            &[Published {
                plugin: "probe",
                component,
                signature: publisher.sign(component, "probe", version),
            }],
        );
    }

    fn release(&self, version: &str, component: &[u8]) {
        self.release_by(&self.acme, version, component);
    }

    async fn installed(&self, source: &str) -> Value {
        let body = json!({"source": source});
        self.install
            .ok(Method::POST, "/v1/plugins", Some(body))
            .await
    }

    async fn refusal(&self, source: &str) -> String {
        let body = json!({"source": source});
        self.install
            .refused(
                StatusCode::BAD_REQUEST,
                Method::POST,
                "/v1/plugins",
                Some(body),
            )
            .await
    }

    async fn updated(&self, name: &str, body: Value) -> Value {
        let path = format!("/v1/plugins/{name}/upgrade");
        self.install.ok(Method::POST, &path, Some(body)).await
    }

    /// Why updating was refused, with the plugin seen to be as it was.
    async fn update_refusal(&self, name: &str, body: Value) -> String {
        let before = self.install.show(name).await;
        let path = format!("/v1/plugins/{name}/upgrade");
        let said = self
            .install
            .refused(StatusCode::BAD_REQUEST, Method::POST, &path, Some(body))
            .await;
        assert_eq!(self.install.show(name).await, before);
        said
    }
}

async fn trust(install: &Install, name: &str, publisher: &Publisher) {
    let body = json!({"name": name, "key": publisher.key, "fingerprint": publisher.fingerprint});
    install.ok(Method::POST, "/v1/publishers", Some(body)).await;
}

async fn logged(install: &Install, action: &str) -> Vec<Value> {
    install
        .log("/v1/install/change-log")
        .await
        .into_iter()
        .filter(|entry| entry.2 == action)
        .map(|entry| entry.3)
        .collect()
}

#[tokio::test]
async fn a_plugin_installs_from_a_release_by_its_naming_convention() {
    let world = World::new().await;
    world.release("1.0.0", probe());
    world.release("1.1.0", &newer());

    let shown = world.installed("github:acme/watch@1.0.0").await;

    assert_eq!(shown["name"], "probe");
    assert_eq!(shown["source"], "github:acme/watch@1.0.0");
    assert_eq!(shown["version"], "1.0.0");
    assert_eq!(shown["sha256"], sha256(probe()));
    assert_eq!(shown["signed_by"]["publisher"], "acme");
    let entry = &logged(&world.install, "install_plugin").await[0];
    assert_eq!(entry["source"], "github:acme/watch@1.0.0");
    assert_eq!(entry["sha256"], sha256(probe()));
    assert_eq!(entry["version"], "1.0.0");
    assert_eq!(entry["publisher_fingerprint"], world.acme.fingerprint);
}

#[tokio::test]
async fn a_tag_without_a_v_names_a_release_too_and_a_release_with_several_needs_a_name() {
    let world = World::new().await;
    let signed = |plugin: &'static str, component: &'static [u8]| Published {
        plugin,
        component,
        signature: world.acme.sign(component, plugin, "2.0.0"),
    };
    world.forge.release(
        &world.source,
        "acme/both",
        "2.0.0",
        &[signed("probe", probe()), signed("example", example())],
    );

    let said = world.refusal("github:acme/both@2.0.0").await;
    assert_eq!(
        said,
        "github:acme/both@2.0.0: unreachable: the release holds more than one plugin, so name \
         one of them in the source: example, probe"
    );

    let shown = world.installed("github:acme/both/example@2.0.0").await;
    assert_eq!(shown["name"], "example");
    assert_eq!(shown["source"], "github:acme/both/example@2.0.0");
}

#[tokio::test]
async fn a_release_that_lacks_a_file_or_fails_a_check_is_refused_with_the_reason() {
    let world = World::new().await;
    for (repository, lacking) in [
        ("acme/nocomponent", ".wasm"),
        ("acme/nosum", ".sha256"),
        ("acme/nosig", ".minisig"),
        ("acme/empty", ""),
    ] {
        world.forge.release(
            &world.source,
            repository,
            "v1.0.0",
            &[Published {
                plugin: "probe",
                component: probe(),
                signature: world.acme.sign(probe(), "probe", "1.0.0"),
            }],
        );
        world.forge.without(repository, lacking);
    }
    // Signed as another version than the release's.
    world.forge.release(
        &world.source,
        "acme/stale",
        "v2.0.0",
        &[Published {
            plugin: "probe",
            component: probe(),
            signature: world.acme.sign(probe(), "probe", "1.0.0"),
        }],
    );
    let asset = "iof-plugin-probe-1.0.0.wasm";
    let cases = [
        (
            "github:acme/nocomponent/probe@1.0.0",
            format!("unreachable: the release has no asset {asset}"),
        ),
        (
            "github:acme/nosum@1.0.0",
            format!("missing checksum: the release has no asset {asset}.sha256"),
        ),
        (
            "github:acme/nosig@1.0.0",
            format!("missing signature: the release has no asset {asset}.minisig"),
        ),
        (
            "github:acme/empty@1.0.0",
            "unreachable: the release has no asset iof-plugin-<name>-1.0.0.wasm".to_owned(),
        ),
        (
            "github:acme/nosum@9.0.0",
            "unreachable: the repository has no release 9.0.0".to_owned(),
        ),
        (
            "github:acme/none@1.0.0",
            "unreachable: there is no public repository acme/none".to_owned(),
        ),
        (
            "github:acme/stale@2.0.0",
            "bad signature: it is for version 1.0.0, and the release is 2.0.0".to_owned(),
        ),
    ];
    for (source, reason) in cases {
        let said = world.refusal(source).await;
        assert_eq!(said, format!("{source}: {reason}"));
    }
    for source in [
        "github:acme/watch",
        "github:acme@1.0.0",
        "github:../watch@1.0.0",
        "github:acme/..@1.0.0",
        "github:acme/wat?ch@1.0.0",
        "github:acme/watch/a.b@1.0.0",
        "github:acme/watch/a/b@1.0.0",
        "github:acme/watch@latest",
    ] {
        let said = world.refusal(source).await;
        assert!(
            said.starts_with(&format!("{source}: unreachable: write a release as ")),
            "{said}"
        );
    }
    let listed = world.install.ok(Method::GET, "/v1/plugins", None).await;
    assert_eq!(listed["plugins"], json!([]));
}

#[tokio::test]
async fn an_update_takes_the_highest_version_and_keeps_what_the_admin_set() {
    let world = World::new().await;
    world.release("1.0.0", probe());
    world.installed("github:acme/watch@1.0.0").await;
    let install = &world.install;
    let grant = json!({"projects": ["default"], "storage_bytes": 1024});
    install
        .ok(Method::PUT, "/v1/plugins/probe/grant", Some(grant))
        .await;
    let limits = json!({"memory_bytes": 67_108_864});
    install
        .ok(Method::PUT, "/v1/plugins/probe/limits", Some(limits))
        .await;
    let settings = json!({"settings": {"on_event": "log kept"}});
    install
        .ok(Method::PUT, "/v1/plugins/probe/settings", Some(settings))
        .await;
    install
        .ok(
            Method::PUT,
            "/v1/plugins/probe/enabled",
            Some(json!({"enabled": true})),
        )
        .await;
    sqlx::query("INSERT INTO plugin_storage (plugin, key, value) SELECT id, 'k', $1 FROM plugins")
        .bind(b"v".to_vec())
        .execute(&mut *test_database::connection(&install.pool).await)
        .await
        .unwrap();
    let before = install.show("probe").await;
    // Listed out of order: the highest version is taken, not the last.
    world.release("1.10.0", &newer());
    world.release("1.9.0", probe());

    let after = world.updated("probe", json!({})).await;

    assert_eq!(after["version"], "1.10.0");
    assert_eq!(after["source"], "github:acme/watch@1.10.0");
    assert_eq!(after["sha256"], sha256(&newer()));
    assert_eq!(after["grant"], before["grant"]);
    assert_eq!(after["settings"], before["settings"]);
    assert_eq!(after["enabled"], true);
    assert_eq!(after["memory_bytes"], 67_108_864);
    assert_eq!(
        after["call_timeout_ms"],
        before["declared"]["call_timeout_ms"]
    );
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM plugin_storage")
        .fetch_one(install.pool.raw())
        .await
        .unwrap();
    assert_eq!(stored, 1);
    let entry = &logged(install, "upgrade_plugin").await[0];
    assert_eq!(entry["source"], "github:acme/watch@1.10.0");
    assert_eq!(entry["sha256"], sha256(&newer()));
    assert_eq!(entry["version"], "1.10.0");
    assert_eq!(entry["publisher_fingerprint"], world.acme.fingerprint);

    let said = world.update_refusal("probe", json!({})).await;
    assert_eq!(
        said,
        "the plugin \"probe\": there is no newer version: it is at 1.10.0, and the newest \
         release is 1.10.0"
    );
}

#[tokio::test]
async fn an_update_keeps_a_limit_given_as_what_the_old_version_declared() {
    for limit in ["memory_bytes", "call_timeout_ms"] {
        let world = World::new().await;
        world.release("1.0.0", probe());
        let installed = world.installed("github:acme/watch@1.0.0").await;
        assert_eq!(
            installed["given"],
            json!({"memory_bytes": null, "call_timeout_ms": null})
        );
        let declared = installed["declared"][limit].clone();
        world
            .install
            .ok(
                Method::PUT,
                "/v1/plugins/probe/limits",
                Some(json!({limit: declared})),
            )
            .await;
        world.release("1.1.0", &needing_more(limit));

        let after = world.updated("probe", json!({})).await;

        assert!(after["declared"][limit].as_u64() > declared.as_u64());
        assert_eq!(after[limit], declared, "{limit}");
        assert_eq!(after["given"][limit], declared, "{limit}");
    }
}

#[tokio::test]
async fn an_update_takes_the_newer_need_of_a_limit_nobody_gave() {
    let world = World::new().await;
    world.release("1.0.0", probe());
    let installed = world.installed("github:acme/watch@1.0.0").await;
    world.release("1.1.0", &needing_more("memory_bytes"));

    let after = world.updated("probe", json!({})).await;

    assert!(after["memory_bytes"].as_u64() > installed["memory_bytes"].as_u64());
    assert_eq!(after["memory_bytes"], after["declared"]["memory_bytes"]);
}

#[tokio::test]
async fn a_limit_given_at_install_or_by_configuration_is_kept_by_an_update() {
    let world = World::new().await;
    world.release("1.0.0", probe());
    let declared = world.installed("github:acme/watch@1.0.0").await["declared"].clone();
    let install = &world.install;
    install.ok(Method::DELETE, "/v1/plugins/probe", None).await;
    let body = json!({
        "source": "github:acme/watch@1.0.0",
        "memory_bytes": declared["memory_bytes"],
    });
    let installed = install.ok(Method::POST, "/v1/plugins", Some(body)).await;
    assert_eq!(installed["given"]["memory_bytes"], declared["memory_bytes"]);

    // The entry gives the other limit as declared too, which changes no limit.
    let configured = Configured {
        source: Some("github:acme/watch@1.0.0".to_owned()),
        memory_bytes: declared["memory_bytes"].as_u64(),
        call_timeout_ms: declared["call_timeout_ms"].as_u64(),
        ..Configured::default()
    };
    install.plugins.configure(&[configured]).await.unwrap();
    assert_eq!(install.show("probe").await["given"], declared);

    world.release("1.1.0", &needing_more("call_timeout_ms"));
    let after = world.updated("probe", json!({})).await;
    assert_eq!(after["call_timeout_ms"], declared["call_timeout_ms"]);
    assert_eq!(after["given"], declared);
}

#[tokio::test]
async fn a_checksum_pins_what_a_release_serves() {
    let world = World::new().await;
    world.release("1.0.0", probe());
    let pinned = |sum: String| json!({"source": "github:acme/watch@1.0.0", "sha256": sum});

    let said = world
        .install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::POST,
            "/v1/plugins",
            Some(pinned(sha256(&newer()))),
        )
        .await;
    assert!(
        said.starts_with("github:acme/watch@1.0.0: checksum mismatch"),
        "{said}"
    );

    let shown = world
        .install
        .ok(Method::POST, "/v1/plugins", Some(pinned(sha256(probe()))))
        .await;
    assert_eq!(shown["sha256"], sha256(probe()));
}

#[tokio::test]
async fn an_update_that_fails_a_check_leaves_the_installed_plugin() {
    let world = World::new().await;
    world.release("2.0.0", probe());
    world.installed("github:acme/watch@2.0.0").await;

    // An older release.
    world.release("1.0.0", &newer());
    let mut said = world.update_refusal("probe", json!({})).await;
    assert!(said.contains("there is no newer version"), "{said}");

    // Another declared name.
    world.forge.release(
        &world.source,
        "acme/watch",
        "v3.0.0",
        &[Published {
            plugin: "probe",
            component: example(),
            signature: world.acme.sign(example(), "example", "3.0.0"),
        }],
    );
    said = world.update_refusal("probe", json!({})).await;
    assert_eq!(
        said,
        "the plugin \"probe\": the newer component declares the name \"example\", and the \
         installed one \"probe\""
    );

    // Another publisher, trusted or not.
    let other = Publisher::new();
    world.release_by(&other, "4.0.0", &newer());
    said = world.update_refusal("probe", json!({})).await;
    assert!(said.contains("untrusted key"), "{said}");
    trust(&world.install, "other", &other).await;
    said = world.update_refusal("probe", json!({})).await;
    assert!(
        said.starts_with(&format!(
            "the plugin \"probe\": the newer version is signed by another publisher, with the \
             fingerprint {}",
            other.fingerprint
        )),
        "{said}"
    );
    said = world
        .update_refusal("probe", json!({"publisher": "0".repeat(64)}))
        .await;
    assert!(
        said.contains("no trusted publisher has the fingerprint"),
        "{said}"
    );

    // A bad signature.
    world.forge.release(
        &world.source,
        "acme/watch",
        "v5.0.0",
        &[Published {
            plugin: "probe",
            component: &newer(),
            signature: world.acme.sign(b"other bytes", "probe", "5.0.0"),
        }],
    );
    said = world.update_refusal("probe", json!({})).await;
    assert!(said.contains("bad signature"), "{said}");

    // A release that lacks its signature or its checksum.
    world.release("6.0.0", &newer());
    world.forge.without("acme/watch", ".minisig");
    said = world.update_refusal("probe", json!({})).await;
    assert!(
        said.starts_with("the plugin \"probe\": github:acme/watch@6.0.0: missing signature"),
        "{said}"
    );
    world.forge.without("acme/watch", ".sha256");
    said = world.update_refusal("probe", json!({})).await;
    assert!(said.contains("missing checksum"), "{said}");

    // A need over the maximum.
    world.release("7.0.0", &newer());
    world
        .install
        .plugins
        .set_maximum(iof_server::plugins::Maximum {
            memory_bytes: Some(1),
            call_timeout_ms: None,
        })
        .await
        .unwrap();
    said = world.update_refusal("probe", json!({})).await;
    assert!(said.contains("passes this install's maximum"), "{said}");
}

/// A newer version is checked as an install is, so one whose input names for its choices
/// an action it no longer describes, or one that now changes something, is refused and the
/// installed one kept (IOF-393).
#[tokio::test]
async fn an_update_whose_choices_name_an_action_it_dropped_or_changed_is_refused() {
    let world = World::new().await;
    let picking = || Described {
        name: "pick",
        needs: Needs::SettingAFlag,
        changes: true,
        input: json!({"type": "object", "properties": {"kind": {"type": "string",
            "iof-choices": {"action": "kinds", "list": "kinds", "value": "id",
                            "label": "name"}}}}),
    };
    let kinds = |changes| Described {
        name: "kinds",
        needs: Needs::Reading,
        changes,
        input: json!({"type": "object"}),
    };
    world.release(
        "1.0.0",
        &text_plugin_describing("probe", &[picking(), kinds(false)]),
    );
    world.installed("github:acme/watch@1.0.0").await;

    world.release("2.0.0", &text_plugin_describing("probe", &[picking()]));
    let said = world.update_refusal("probe", json!({})).await;
    assert!(
        said.contains(
            "whose \"kind\" takes its choices from \"kinds\", which it does not describe"
        ),
        "{said}"
    );
    world.release(
        "3.0.0",
        &text_plugin_describing("probe", &[picking(), kinds(true)]),
    );
    let said = world.update_refusal("probe", json!({})).await;
    assert!(said.contains("which says it changes something"), "{said}");
}

#[tokio::test]
async fn a_publisher_that_changes_its_key_is_followed_when_named() {
    let world = World::new().await;
    world.release("1.0.0", probe());
    world.installed("github:acme/watch@1.0.0").await;
    let next = Publisher::new();
    trust(&world.install, "acme-next", &next).await;
    world.release_by(&next, "1.1.0", &newer());

    let after = world
        .updated(
            "probe",
            json!({"publisher": next.fingerprint.to_uppercase()}),
        )
        .await;

    assert_eq!(after["version"], "1.1.0");
    assert_eq!(after["signed_by"]["publisher"], "acme-next");
}

#[tokio::test]
async fn a_second_plugin_in_a_newer_release_does_not_stop_an_update() {
    let world = World::new().await;
    world.release("1.0.0", probe());
    world.installed("github:acme/watch@1.0.0").await;
    world.forge.release(
        &world.source,
        "acme/watch",
        "v1.1.0",
        &[
            Published {
                plugin: "example",
                component: example(),
                signature: world.acme.sign(example(), "example", "1.1.0"),
            },
            Published {
                plugin: "probe",
                component: &newer(),
                signature: world.acme.sign(&newer(), "probe", "1.1.0"),
            },
        ],
    );

    let after = world.updated("probe", json!({})).await;

    assert_eq!(after["source"], "github:acme/watch/probe@1.1.0");
}

#[tokio::test]
async fn only_a_release_install_is_updated_and_only_by_a_system_admin() {
    let world = World::new().await;
    let url = world.source.publish(
        "/probe.wasm",
        probe(),
        &world.acme.sign(probe(), "probe", "1.0.0"),
    );
    world.installed(&url).await;

    let said = world.update_refusal("probe", json!({})).await;
    assert_eq!(
        said,
        "the plugin \"probe\": it has no versions: only a plugin installed from a \
         repository's release is updated"
    );
    assert_eq!(world.forge.listed(), 0);

    world
        .install
        .refused(
            StatusCode::NOT_FOUND,
            Method::POST,
            "/v1/plugins/nothing/upgrade",
            Some(json!({})),
        )
        .await;
    // The route was named with a verb the web UI design's list replaces (IOF-406), and has
    // no alias.
    let (status, _) = world
        .install
        .call(
            &world.install.root,
            "default",
            Method::POST,
            "/v1/plugins/probe/update",
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = world
        .install
        .call(
            &world.install.connector,
            "default",
            Method::POST,
            "/v1/plugins/probe/upgrade",
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_plugin_changed_while_its_update_is_checked_is_left_alone() {
    let world = World::new().await;
    world.release("1.0.0", probe());
    world.installed("github:acme/watch@1.0.0").await;
    world.release("1.1.0", &newer());
    world.forge.meanwhile(
        world.install.pool.clone(),
        "UPDATE plugins SET source = 'github:acme/watch@1.0.5'",
    );

    let said = world
        .install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::POST,
            "/v1/plugins/probe/upgrade",
            Some(json!({})),
        )
        .await;

    assert_eq!(
        said,
        "the plugin \"probe\" changed while it was being updated: try again"
    );
    assert_eq!(world.install.show("probe").await["version"], "1.0.0");
}

#[tokio::test]
async fn a_configured_release_is_taken_up_once_and_an_update_stands() {
    let world = World::new().await;
    world.release("1.0.0", probe());
    let entries = [Configured {
        source: Some("github:acme/watch@1.0.0".to_owned()),
        ..Configured::default()
    }];
    world.install.plugins.configure(&entries).await.unwrap();
    world.release("1.1.0", &newer());
    world.updated("probe", json!({})).await;
    let listed = world.forge.listed();
    let asked = world.source.asked().len();

    world.install.plugins.configure(&entries).await.unwrap();

    assert_eq!(world.install.show("probe").await["version"], "1.1.0");
    assert_eq!(world.forge.listed(), listed);
    assert_eq!(world.source.asked().len(), asked);
}

/// A release of the probe plugin as GitHub's API answers one.
fn github_release(source: &Source, tag: &str, draft: bool, prerelease: bool) -> Value {
    let version = tag.trim_start_matches('v');
    let asset = |ending: &str| {
        let name = format!("iof-plugin-probe-{version}.wasm{ending}");
        json!({"name": name, "browser_download_url": format!("{}/d/{name}", source.url)})
    };
    json!({
        "tag_name": tag,
        "draft": draft,
        "prerelease": prerelease,
        "assets": [asset(""), asset(".sha256"), asset(".minisig")],
    })
}

#[tokio::test]
async fn github_lists_every_page_of_releases_but_drafts_and_pre_releases() {
    let source = Source::start();
    let acme = Publisher::new();
    let mut options = options(None);
    options.sources.roots = vec![source.root.clone()];
    options.sources.forge = Arc::new(Github::at(&source.url));
    let install = Install::with(options).await;
    trust(&install, "acme", &acme).await;
    let mut first: Vec<Value> = (0..28)
        .map(|patch| github_release(&source, &format!("v0.0.{patch}"), false, false))
        .collect();
    first.push(github_release(&source, "v8.0.0", true, false));
    first.push(github_release(&source, "v9.0.0", false, true));
    let page = |page: u32| format!("/repos/acme/watch/releases?per_page=30&page={page}");
    source.limited(&page(1), 1, json!(first).to_string().as_bytes());
    let second = json!([github_release(&source, "v1.0.0", false, false)]);
    source.put(&page(2), second.to_string().as_bytes());
    for (version, component) in [("0.0.0", probe().to_vec()), ("1.0.0", newer())] {
        let name = format!("iof-plugin-probe-{version}.wasm");
        source.publish(
            &format!("/d/{name}"),
            &component,
            &acme.sign(&component, "probe", version),
        );
    }
    let body = json!({"source": "github:acme/watch@0.0.0"});
    install.ok(Method::POST, "/v1/plugins", Some(body)).await;

    let after = install
        .ok(Method::POST, "/v1/plugins/probe/upgrade", Some(json!({})))
        .await;

    assert_eq!(after["version"], "1.0.0");
    assert!(source.agents().iter().all(|agent| agent == "iof-server"));
}

#[tokio::test]
async fn github_says_what_it_could_not_list() {
    let source = Source::start();
    let mut options = options(None);
    options.sources.roots = vec![source.root.clone()];
    options.sources.forge = Arc::new(Github::at(&source.url));
    let install = Install::with(options).await;
    source.put("/repos/acme/junk/releases", b"junk");
    source.status("/repos/acme/denied/releases", StatusCode::FORBIDDEN);

    for (repository, reason) in [
        ("none", "there is no public repository acme/none"),
        ("junk", "its answer is not a list of releases"),
        ("denied", "it answered 403 Forbidden"),
    ] {
        let source = format!("github:acme/{repository}@1.0.0");
        let said = install
            .refused(
                StatusCode::BAD_REQUEST,
                Method::POST,
                "/v1/plugins",
                Some(json!({"source": source})),
            )
            .await;
        assert_eq!(said, format!("{source}: unreachable: {reason}"));
    }
}
