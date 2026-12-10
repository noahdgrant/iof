//! Installing a plugin from an `https` URL, and publisher signatures (IOF-302, IOF-304,
//! IOF-309 to IOF-313). See `design/plugin-sources/v1.md`. The source is a local HTTPS
//! server, and the keys are made for each test in place of IoF's.

use std::path::PathBuf;
use std::sync::OnceLock;

use axum::http::{Method, StatusCode};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use iof_server::plugins::publishers::Entry;
use iof_server::plugins::{Configured, Options};
use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "support/source.rs"]
mod source;
#[allow(dead_code)]
#[path = "support/plugins.rs"]
mod support;
use source::{Publisher, Source, sha256};
use support::{Install, component, options};

/// The probe plugin, which declares the name `probe`.
fn probe() -> &'static [u8] {
    static BUILT: OnceLock<Vec<u8>> = OnceLock::new();
    BUILT.get_or_init(|| component("probe"))
}

fn trusting(source: &Source, iof: Option<&Publisher>) -> Options {
    let mut options = options(None);
    options.sources.roots = vec![source.root.clone()];
    options.sources.iof_key = iof.map(|publisher| publisher.key.clone());
    options
}

/// A server that trusts the local source's certificate, and `publisher` as "acme".
async fn trusted(source: &Source, publisher: &Publisher) -> Install {
    let install = Install::with(trusting(source, None)).await;
    trust(&install, "acme", publisher).await;
    install
}

async fn trust(install: &Install, name: &str, publisher: &Publisher) -> Value {
    let body = json!({"name": name, "key": publisher.key, "fingerprint": publisher.fingerprint});
    install.ok(Method::POST, "/v1/publishers", Some(body)).await
}

/// Why installing this was refused.
async fn refusal(install: &Install, body: Value) -> String {
    install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::POST,
            "/v1/plugins",
            Some(body),
        )
        .await
}

async fn installed(install: &Install, body: Value) -> Value {
    install.ok(Method::POST, "/v1/plugins", Some(body)).await
}

async fn count(install: &Install) -> usize {
    install.ok(Method::GET, "/v1/plugins", None).await["plugins"]
        .as_array()
        .unwrap()
        .len()
}

/// The install change log's entries of this action.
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
async fn a_signed_plugin_installs_from_a_url_and_says_where_it_came_from() {
    let source = Source::start();
    let acme = Publisher::new();
    let install = trusted(&source, &acme).await;
    let url = source.publish(
        "/p/probe.wasm",
        probe(),
        &acme.sign(probe(), "probe", "1.2.0"),
    );

    let shown = installed(&install, json!({"source": url})).await;

    assert_eq!(shown["name"], "probe");
    assert_eq!(shown["state"], "off");
    assert_eq!(shown["source"], url);
    assert_eq!(shown["version"], "1.2.0");
    assert_eq!(
        shown["signed_by"],
        json!({"publisher": "acme", "fingerprint": acme.fingerprint, "trusted": true})
    );
    assert_eq!(install.show("probe").await, shown);
    let entry = &logged(&install, "install_plugin").await[0];
    assert_eq!(entry["source"], url);
    assert_eq!(entry["sha256"], sha256(probe()));
    assert_eq!(entry["version"], "1.2.0");
    assert_eq!(entry["publisher_fingerprint"], acme.fingerprint);
}

#[tokio::test]
async fn a_download_that_fails_a_check_is_refused_with_the_reason() {
    let source = Source::start();
    let acme = Publisher::new();
    let stranger = Publisher::new();
    let install = trusted(&source, &acme).await;
    let good = acme.sign(probe(), "probe", "1.0.0");
    let publish = |path: &str, signature: &str| source.publish(path, probe(), signature);

    let mut cases: Vec<(String, &str)> = Vec::new();
    cases.push((
        format!("{}/none.wasm", source.url),
        "unreachable: the server has no such file",
    ));
    cases.push(("https://127.0.0.1:1/p.wasm".to_owned(), "unreachable: "));
    cases.push((
        source.url.replace("https:", "http:") + "/p.wasm",
        "unreachable: only an https URL is downloaded",
    ));
    cases.push((
        source.url.replace("https://", "https://me:secret@") + "/p.wasm",
        "unreachable: a URL with a user or password is not downloaded",
    ));
    cases.push(("not a url".to_owned(), "unreachable: it is not a URL"));

    let url = publish("/insecure.wasm", &good);
    source.redirect("/insecure.wasm", "http://127.0.0.1:1/p.wasm");
    cases.push((url, "unreachable: "));

    let url = publish("/gone.wasm", &good);
    source.status("/gone.wasm.sha256", StatusCode::FORBIDDEN);
    cases.push((url, "unreachable: it answered 403 Forbidden"));

    let url = publish("/nosum.wasm", &good);
    source.remove("/nosum.wasm.sha256");
    cases.push((url, "missing checksum"));

    let url = publish("/sum.wasm", &good);
    source.put(
        "/sum.wasm.sha256",
        format!("{}  p\n", "0".repeat(64)).as_bytes(),
    );
    cases.push((url, "checksum mismatch"));

    let url = publish("/unsigned.wasm", &good);
    source.remove("/unsigned.wasm.minisig");
    cases.push((url, "missing signature"));

    cases.push((
        publish("/stranger.wasm", &stranger.sign(probe(), "probe", "1.0.0")),
        "untrusted key: it is signed with the key ID ",
    ));
    cases.push((
        publish(
            "/altered.wasm",
            &acme.sign(b"another component", "probe", "1.0.0"),
        ),
        "bad signature: it does not match the component",
    ));
    cases.push((
        publish("/junk.wasm", "junk"),
        "bad signature: it is not a minisign one",
    ));
    cases.push((
        publish("/comment.wasm", &acme.sign_as(probe(), "timestamp:1")),
        "bad signature: its trusted comment is not",
    ));
    cases.push((
        publish("/version.wasm", &acme.sign(probe(), "probe", "one")),
        "bad signature: its trusted comment is not",
    ));
    cases.push((
        publish("/other.wasm", &acme.sign(probe(), "watch", "1.0.0")),
        "bad signature: it is for the plugin \"watch\", and the component declares \"probe\"",
    ));
    // The signature covers the trusted comment too.
    let renamed = acme
        .sign(probe(), "probe", "1.0.0")
        .replace("version:1.0.0", "version:9.0.0");
    cases.push((publish("/comment2.wasm", &renamed), "bad signature: "));

    for (url, reason) in cases {
        let said = refusal(&install, json!({"source": url})).await;
        assert!(
            said.starts_with(&format!("{url}: {reason}")),
            "{url}: {said:?} lacks {reason:?}"
        );
        // Nothing of what was downloaded is quoted.
        assert!(!said.contains("junk\n"), "{said}");
    }
    assert_eq!(count(&install).await, 0);
}

#[tokio::test]
async fn a_failure_that_can_pass_is_tried_again_and_no_other() {
    let source = Source::start();
    let acme = Publisher::new();
    let install = trusted(&source, &acme).await;
    let url = source.publish("/p.wasm", probe(), &acme.sign(probe(), "probe", "1.0.0"));
    source.flaky("/p.wasm", 2, probe());
    installed(&install, json!({"source": url})).await;
    let tried = |path: &str| source.asked().iter().filter(|asked| *asked == path).count();
    assert_eq!(tried("/p.wasm"), 3);

    source.status("/down.wasm", StatusCode::BAD_GATEWAY);
    let url = format!("{}/down.wasm", source.url);
    let said = refusal(&install, json!({"source": url})).await;
    assert!(
        said.contains("unreachable: it answered 502 Bad Gateway"),
        "{said}"
    );
    assert_eq!(tried("/down.wasm"), 3);

    source.drop_connection("/dropped.wasm");
    source.cut_off("/cut.wasm");
    for path in ["/dropped.wasm", "/cut.wasm"] {
        let url = format!("{}{path}", source.url);
        refusal(&install, json!({"source": url})).await;
        assert_eq!(tried(path), 3, "{path}");
    }

    let url = format!("{}/absent.wasm", source.url);
    refusal(&install, json!({"source": url})).await;
    assert_eq!(tried("/absent.wasm"), 1);

    // A failure nobody has classified is not repeated.
    source.overfill("/overfull.wasm");
    let url = format!("{}/overfull.wasm", source.url);
    let said = refusal(&install, json!({"source": url})).await;
    assert!(said.starts_with(&format!("{url}: unreachable: ")), "{said}");
    assert_eq!(tried("/overfull.wasm"), 1);
}

#[tokio::test]
async fn a_download_is_held_to_the_size_limit_the_wanted_checksum_and_the_request_timeout() {
    let source = Source::start();
    let acme = Publisher::new();
    let url = source.publish("/p.wasm", probe(), &acme.sign(probe(), "probe", "1.0.0"));
    let mut small = trusting(&source, Some(&acme));
    small.sources.max_bytes = Some(10);
    let said = refusal(&Install::with(small).await, json!({"source": url})).await;
    assert!(
        said.contains("larger than the server's max_body_bytes"),
        "{said}"
    );

    let mut hurried = trusting(&source, Some(&acme));
    hurried.sources.request_timeout = Some(std::time::Duration::ZERO);
    let said = refusal(&Install::with(hurried).await, json!({"source": url})).await;
    assert!(
        said.contains("unreachable: the download took too long"),
        "{said}"
    );

    let install = Install::with(trusting(&source, Some(&acme))).await;
    let said = refusal(&install, json!({"source": url, "sha256": "0".repeat(64)})).await;
    assert!(said.contains("checksum mismatch"), "{said}");
    installed(
        &install,
        json!({"source": url, "sha256": sha256(probe()).to_uppercase()}),
    )
    .await;
}

#[tokio::test]
async fn a_new_install_trusts_iofs_key_only_and_others_are_added_by_fingerprint() {
    let source = Source::start();
    let (iof, acme, other) = (Publisher::new(), Publisher::new(), Publisher::new());
    let install = Install::with(trusting(&source, Some(&iof))).await;
    assert_eq!(
        install.ok(Method::GET, "/v1/publishers", None).await,
        json!({"publishers": [
            {"name": "iof", "key": iof.key, "fingerprint": iof.fingerprint, "built_in": true},
        ]})
    );
    let post = |name: &str, key: &str, fingerprint: &str| {
        Some(json!({"name": name, "key": key, "fingerprint": fingerprint}))
    };
    for (status, body, sentence) in [
        (
            StatusCode::BAD_REQUEST,
            post("acme", &acme.key, &other.fingerprint),
            "the fingerprint is not the key's",
        ),
        (
            StatusCode::BAD_REQUEST,
            post("acme", "nonsense", &acme.fingerprint),
            "not a minisign public key",
        ),
        (
            StatusCode::BAD_REQUEST,
            post("a b", &acme.key, &acme.fingerprint),
            "cannot name a publisher",
        ),
        (
            StatusCode::CONFLICT,
            post("iof", &acme.key, &acme.fingerprint),
            "a publisher named \"iof\" is already trusted",
        ),
        (
            StatusCode::CONFLICT,
            post("mine", &iof.key, &iof.fingerprint),
            "already trusted, as the publisher \"iof\"",
        ),
    ] {
        let said = install
            .refused(status, Method::POST, "/v1/publishers", body)
            .await;
        assert!(said.contains(sentence), "{said:?} lacks {sentence:?}");
    }
    trust(&install, "acme", &acme).await;
    let said = install
        .refused(
            StatusCode::CONFLICT,
            Method::POST,
            "/v1/publishers",
            post("acme", &other.key, &other.fingerprint),
        )
        .await;
    assert!(said.contains("a publisher named \"acme\""), "{said}");
    let said = install
        .refused(
            StatusCode::BAD_REQUEST,
            Method::DELETE,
            "/v1/publishers/iof",
            None,
        )
        .await;
    assert!(said.contains("IoF's own"), "{said}");
    install
        .refused(
            StatusCode::NOT_FOUND,
            Method::DELETE,
            "/v1/publishers/no",
            None,
        )
        .await;
    assert_eq!(
        logged(&install, "add_publisher").await,
        [json!({"name": "acme", "fingerprint": acme.fingerprint})]
    );
}

#[tokio::test]
async fn removing_a_publisher_names_its_plugins_which_stay_and_it_signs_no_more() {
    let source = Source::start();
    let acme = Publisher::new();
    let install = trusted(&source, &acme).await;
    let url = source.publish("/p.wasm", probe(), &acme.sign(probe(), "probe", "1.0.0"));
    installed(&install, json!({"source": url})).await;
    install.enable("probe", true).await;

    let answer = install
        .ok(Method::DELETE, "/v1/publishers/acme", None)
        .await;

    assert_eq!(answer, json!({"plugins": ["probe"]}));
    let shown = install.show("probe").await;
    assert_eq!(shown["state"], "running");
    assert_eq!(
        shown["signed_by"],
        json!({"publisher": "acme", "fingerprint": acme.fingerprint, "trusted": false})
    );
    let said = refusal(&install, json!({"source": url, "name": "again"})).await;
    assert!(said.contains("untrusted key"), "{said}");
    assert_eq!(
        logged(&install, "remove_publisher").await,
        [json!({"name": "acme", "fingerprint": acme.fingerprint})]
    );

    trust(&install, "acme", &acme).await;
    installed(&install, json!({"source": url, "name": "again"})).await;
}

#[tokio::test]
async fn a_file_may_be_unsigned_unless_the_install_requires_signatures() {
    let source = Source::start();
    let acme = Publisher::new();
    let install = trusted(&source, &acme).await;
    let file = BASE64.encode(probe());

    let shown = installed(&install, json!({"component": file, "name": "plain"})).await;
    assert_eq!(shown["signed_by"], Value::Null);
    assert_eq!(shown["source"], Value::Null);

    let signature = acme.sign(probe(), "probe", "2.0.0");
    let body = json!({"component": file, "signature": signature, "name": "signed"});
    let shown = installed(&install, body).await;
    assert_eq!(shown["signed_by"]["publisher"], "acme");
    assert_eq!(shown["version"], "2.0.0");

    // A signature that is given is never ignored.
    let body = json!({"component": file, "signature": "junk", "name": "bad"});
    let said = refusal(&install, body).await;
    assert!(said.starts_with("the file: bad signature"), "{said}");

    install.plugins.require_signatures(true).await.unwrap();
    install.plugins.require_signatures(true).await.unwrap();
    let said = refusal(&install, json!({"component": file, "name": "late"})).await;
    assert!(said.starts_with("the file: missing signature"), "{said}");
    let body = json!({"component": file, "signature": signature, "name": "late"});
    installed(&install, body).await;
    assert_eq!(install.show("plain").await["state"], "off");
    assert_eq!(
        logged(&install, "set_require_plugin_signatures").await,
        [json!({"require_plugin_signatures": true})]
    );
}

#[tokio::test]
async fn an_install_names_a_component_or_a_source() {
    let source = Source::start();
    let install = Install::with(trusting(&source, None)).await;
    for body in [json!({}), json!({"component": "", "source": source.url})] {
        let said = refusal(&install, body).await;
        assert!(said.contains("\"component\" or \"source\""), "{said}");
    }
    let said = refusal(&install, json!({"source": source.url, "signature": "x"})).await;
    assert!(said.contains("leave out \"signature\""), "{said}");
    let body = json!({"component": BASE64.encode(probe()), "sha256": "ab"});
    let said = refusal(&install, body).await;
    assert!(said.contains("checksum mismatch"), "{said}");
}

#[tokio::test]
async fn only_an_install_admin_manages_publishers() {
    let install = Install::new().await;
    let key = install
        .ok(
            Method::POST,
            "/v1/keys",
            Some(json!({"name": "boss", "kind": "operator", "role": "admin"})),
        )
        .await;
    let admin = key["key"].as_str().unwrap().to_owned();
    let url = json!({"source": "https://127.0.0.1:1/p.wasm"});
    for (method, path, body) in [
        (Method::GET, "/v1/publishers", None),
        (
            Method::POST,
            "/v1/publishers",
            Some(json!({"name": "a", "key": "b", "fingerprint": "c"})),
        ),
        (Method::DELETE, "/v1/publishers/a", None),
        (Method::POST, "/v1/plugins", Some(url)),
    ] {
        for token in [&admin, &install.connector] {
            let (status, answer) = install
                .call(token, "default", method.clone(), path, body.clone())
                .await;
            assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}: {answer}");
        }
    }
}

// The configuration file.

fn entry(url: &str) -> Configured {
    Configured {
        source: Some(url.to_owned()),
        ..Configured::default()
    }
}

#[tokio::test]
async fn a_configured_source_is_contacted_only_when_the_entry_changes() {
    let source = Source::start();
    let acme = Publisher::new();
    let install = trusted(&source, &acme).await;
    let url = source.publish("/p.wasm", probe(), &acme.sign(probe(), "probe", "1.0.0"));
    let enabled = Configured {
        enabled: Some(true),
        ..entry(&url)
    };

    install
        .plugins
        .configure(std::slice::from_ref(&enabled))
        .await
        .unwrap();
    assert_eq!(install.show("probe").await["state"], "running");
    assert_eq!(install.show("probe").await["source"], url);
    let asked = source.asked().len();

    // A restart, with the source gone and a check-in, asks it nothing.
    source.remove("/p.wasm");
    let again = install.restarted().await;
    again.plugins.configure(&[enabled]).await.unwrap();
    again.check_in().await;
    again.plugins.run_due().await;
    assert_eq!(source.asked().len(), asked);

    // An install from a file goes on with every source unreachable.
    let body = json!({"component": BASE64.encode(probe()), "name": "from-file"});
    installed(&install, body).await;

    // A changed entry is downloaded again, and a source that is down stops the start.
    let changed = Configured {
        sha256: Some(sha256(probe())),
        ..entry(&format!("{}/q.wasm", source.url))
    };
    let said = install.plugins.configure(&[changed]).await.unwrap_err();
    assert!(said.contains("unreachable"), "{said}");
}

#[tokio::test]
async fn a_matching_sha256_added_to_a_nameless_entry_is_only_recorded() {
    let source = Source::start();
    let acme = Publisher::new();
    let install = trusted(&source, &acme).await;
    let url = source.publish("/p.wasm", probe(), &acme.sign(probe(), "probe", "1.0.0"));
    install.plugins.configure(&[entry(&url)]).await.unwrap();
    source.remove("/p.wasm");
    let asked = source.asked().len();
    let pinned = Configured {
        sha256: Some(sha256(probe())),
        ..entry(&url)
    };

    install.plugins.configure(&[pinned]).await.unwrap();

    assert_eq!(source.asked().len(), asked);
    assert_eq!(count(&install).await, 1);
}

#[tokio::test]
async fn a_changed_sha256_takes_up_what_the_same_url_now_serves() {
    let source = Source::start();
    let acme = Publisher::new();
    let install = trusted(&source, &acme).await;
    // The same plugin with one more, empty, custom section.
    let newer = [probe(), &[0, 2, 1, b'v']].concat();
    for (component, version) in [(probe(), "1.0.0"), (&newer[..], "2.0.0")] {
        let signature = acme.sign(component, "probe", version);
        let url = source.publish("/p.wasm", component, &signature);
        let pinned = Configured {
            sha256: Some(sha256(component)),
            ..entry(&url)
        };

        install.plugins.configure(&[pinned]).await.unwrap();

        let shown = install.show("probe").await;
        assert_eq!(shown["version"], version);
        assert_eq!(shown["sha256"], sha256(component));
    }
    assert_eq!(count(&install).await, 1);
}

#[tokio::test]
async fn a_nameless_entry_never_hands_a_grant_to_a_component_of_another_name() {
    let source = Source::start();
    let acme = Publisher::new();
    let install = trusted(&source, &acme).await;
    let example = component("example");
    let publish = |component: &[u8], name: &str| {
        let url = source.publish("/p.wasm", component, &acme.sign(component, name, "1.0.0"));
        Configured {
            sha256: Some(sha256(component)),
            ..entry(&url)
        }
    };
    let first = publish(probe(), "probe");
    install.plugins.configure(&[first]).await.unwrap();
    install
        .grant("probe", json!({"projects": ["default"]}))
        .await;
    let granted = install.show("probe").await;

    let second = publish(&example, "example");
    install.plugins.configure(&[second]).await.unwrap();

    let shown = install.show("example").await;
    assert_eq!(shown["sha256"], sha256(&example));
    assert_eq!(shown["state"], "off");
    assert_eq!(shown["grant"]["projects"], json!([]));
    assert_eq!(install.show("probe").await, granted);

    // Without the pin, the entry is about the plugin it installed last.
    let unpinned = Configured {
        enabled: Some(true),
        ..entry(&format!("{}/p.wasm", source.url))
    };
    let asked = source.asked().len();
    install.plugins.configure(&[unpinned]).await.unwrap();
    assert_eq!(source.asked().len(), asked);
    assert_eq!(install.show("example").await["state"], "running");
    assert_eq!(install.show("probe").await, granted);
}

#[tokio::test]
async fn a_configured_entry_takes_the_place_of_what_it_installed() {
    let source = Source::start();
    let acme = Publisher::new();
    let install = trusted(&source, &acme).await;
    let first = source.publish("/1.wasm", probe(), &acme.sign(probe(), "probe", "1.0.0"));
    let second = source.publish("/2.wasm", probe(), &acme.sign(probe(), "probe", "2.0.0"));
    let named = |url: &str| Configured {
        name: Some("watch".to_owned()),
        ..entry(url)
    };

    install.plugins.configure(&[named(&first)]).await.unwrap();
    install
        .grant("watch", json!({"projects": ["default"]}))
        .await;
    install.plugins.configure(&[named(&second)]).await.unwrap();

    let shown = install.show("watch").await;
    assert_eq!(shown["version"], "2.0.0");
    assert_eq!(shown["source"], second);
    assert_eq!(shown["grant"]["projects"], json!(["default"]));
    assert_eq!(count(&install).await, 1);
    let update = &logged(&install, "update_plugin").await[0];
    assert_eq!(update["source"], second);
    assert_eq!(update["publisher_fingerprint"], acme.fingerprint);
}

#[tokio::test]
async fn an_entry_for_what_was_installed_another_way_is_only_recorded() {
    let source = Source::start();
    let acme = Publisher::new();
    let url = source.publish("/p.wasm", probe(), &acme.sign(probe(), "probe", "1.0.0"));
    let named = Configured {
        name: Some("watch".to_owned()),
        sha256: Some(sha256(probe())),
        ..entry(&url)
    };
    for (installed_as, entry) in [("watch", named), ("probe", entry(&url))] {
        let install = trusted(&source, &acme).await;
        installed(&install, json!({"source": url, "name": installed_as})).await;
        let asked = source.asked().len();

        install
            .plugins
            .configure(std::slice::from_ref(&entry))
            .await
            .unwrap();
        install.plugins.configure(&[entry]).await.unwrap();

        assert_eq!(source.asked().len(), asked);
        assert_eq!(count(&install).await, 1);
    }
}

#[tokio::test]
async fn a_plugin_installed_in_place_of_a_configured_one_stands_across_a_restart() {
    let source = Source::start();
    let acme = Publisher::new();
    let signature = acme.sign(probe(), "probe", "1.0.0");
    let example = component("example");
    let install = trusted(&source, &acme).await;
    let url = source.publish("/p.wasm", probe(), &signature);
    let file = install.dir.path().join("probe.wasm");
    std::fs::write(&file, probe()).unwrap();
    let named = Configured {
        name: Some("watch".to_owned()),
        ..entry(&url)
    };
    let filed = Configured {
        name: Some("filed".to_owned()),
        file: Some(file),
        ..Configured::default()
    };
    // By name, by the name the source declares, and from a file.
    let entries = [named, entry(&url), filed];
    install.plugins.configure(&entries).await.unwrap();
    for name in ["watch", "probe", "filed"] {
        let path = format!("/v1/plugins/{name}");
        install.ok(Method::DELETE, &path, None).await;
        let body = json!({"component": BASE64.encode(&example), "name": name});
        installed(&install, body).await;
    }
    source.remove("/p.wasm");
    let asked = source.asked().len();

    let again = install.restarted().await;
    again.plugins.configure(&entries).await.unwrap();

    assert_eq!(source.asked().len(), asked);
    for name in ["watch", "probe", "filed"] {
        assert_eq!(again.show(name).await["sha256"], sha256(&example), "{name}");
    }
}

#[tokio::test]
async fn a_configured_file_takes_its_signature_file() {
    let source = Source::start();
    let acme = Publisher::new();
    let install = trusted(&source, &acme).await;
    let file = install.dir.path().join("probe.wasm");
    let signature = install.dir.path().join("probe.wasm.minisig");
    std::fs::write(&file, probe()).unwrap();
    let unsigned = Configured {
        file: Some(file.clone()),
        ..Configured::default()
    };
    let signed = Configured {
        signature: Some(signature.clone()),
        ..unsigned.clone()
    };

    install
        .plugins
        .configure(std::slice::from_ref(&unsigned))
        .await
        .unwrap();
    assert_eq!(install.show("probe").await["signed_by"], Value::Null);

    // A signature added to the entry is checked, though the file is the same.
    std::fs::write(&signature, "junk").unwrap();
    let said = install
        .plugins
        .configure(std::slice::from_ref(&signed))
        .await
        .unwrap_err();
    assert!(said.contains("bad signature"), "{said}");
    std::fs::write(&signature, acme.sign(probe(), "probe", "1.0.0")).unwrap();
    install
        .plugins
        .configure(std::slice::from_ref(&signed))
        .await
        .unwrap();
    assert_eq!(
        install.show("probe").await["signed_by"]["publisher"],
        "acme"
    );

    // Applied once, a required signature asks nothing more of it.
    install.plugins.require_signatures(true).await.unwrap();
    install.plugins.configure(&[signed]).await.unwrap();
    std::fs::write(&file, component("example")).unwrap();
    let said = install.plugins.configure(&[unsigned]).await.unwrap_err();
    assert!(said.contains("missing signature"), "{said}");
}

#[tokio::test]
async fn an_entry_says_one_thing_to_install() {
    let install = Install::new().await;
    let file = Some(PathBuf::from("a.wasm"));
    let url = Some("https://example.invalid/a.wasm".to_owned());
    for (entry, sentence) in [
        (Configured::default(), "neither file nor source"),
        (
            Configured {
                file: file.clone(),
                source: url.clone(),
                ..Configured::default()
            },
            "both file and source",
        ),
        (
            Configured {
                file: file.clone(),
                sha256: Some("ab".to_owned()),
                ..Configured::default()
            },
            "sha256 goes with source",
        ),
        (
            Configured {
                source: url,
                signature: file,
                ..Configured::default()
            },
            "signature goes with file",
        ),
    ] {
        let said = install.plugins.configure(&[entry]).await.unwrap_err();
        assert!(said.contains(sentence), "{said:?} lacks {sentence:?}");
    }
}

#[tokio::test]
async fn a_publisher_removed_by_an_admin_stays_removed_despite_the_configuration_file() {
    let acme = Publisher::new();
    let install = Install::new().await;
    let entry = Entry {
        name: "acme".to_owned(),
        key: acme.key.clone(),
        fingerprint: acme.fingerprint.clone(),
    };
    let names = async |install: &Install| -> Vec<String> {
        install.ok(Method::GET, "/v1/publishers", None).await["publishers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|publisher| publisher["name"].as_str().unwrap().to_owned())
            .collect()
    };

    install
        .plugins
        .trust(std::slice::from_ref(&entry))
        .await
        .unwrap();
    install
        .plugins
        .trust(std::slice::from_ref(&entry))
        .await
        .unwrap();
    assert_eq!(names(&install).await, ["acme"]);

    install
        .ok(Method::DELETE, "/v1/publishers/acme", None)
        .await;
    let renamed = Entry {
        name: "other".to_owned(),
        ..entry.clone()
    };
    install
        .plugins
        .trust(std::slice::from_ref(&entry))
        .await
        .unwrap();
    install.plugins.trust(&[renamed]).await.unwrap();
    assert_eq!(names(&install).await, [""; 0]);

    let wrong = Entry {
        fingerprint: "00".repeat(32),
        ..entry
    };
    let said = install.plugins.trust(&[wrong]).await.unwrap_err();
    assert!(
        said.contains("the publisher \"acme\": the fingerprint is not the key's"),
        "{said}"
    );
}
